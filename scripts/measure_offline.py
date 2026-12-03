# SPDX-License-Identifier: AGPL-3.0-only
"""Run the real number corpus in a temporary Windows AppContainer with zero capabilities."""
import argparse
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
import msvcrt
import os
from pathlib import Path
import shutil
import socket
import subprocess
import time
import tomllib
import uuid

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--output", type=Path, default=ROOT / "work/native-latency")
parser.add_argument("--program", type=Path, default=ROOT / "target/release/examples/native_latency.exe")
args = parser.parse_args()
OUT = args.output.resolve()
OUT.mkdir(parents=True, exist_ok=True)
RUN = uuid.uuid4().hex[:12]
STAGE = OUT / f"offline-{RUN}"
kernel = c.WinDLL("kernel32", use_last_error=True)
userenv = c.WinDLL("userenv", use_last_error=True)
advapi = c.WinDLL("advapi32", use_last_error=True)
ole32 = c.WinDLL("ole32")


class StartupInfo(c.Structure):
    _fields_ = [
        ("cb", w.DWORD), ("lpReserved", w.LPWSTR), ("lpDesktop", w.LPWSTR),
        ("lpTitle", w.LPWSTR), ("dwX", w.DWORD), ("dwY", w.DWORD),
        ("dwXSize", w.DWORD), ("dwYSize", w.DWORD), ("dwXCountChars", w.DWORD),
        ("dwYCountChars", w.DWORD), ("dwFillAttribute", w.DWORD),
        ("dwFlags", w.DWORD), ("wShowWindow", w.WORD), ("cbReserved2", w.WORD),
        ("lpReserved2", c.c_void_p), ("hStdInput", w.HANDLE),
        ("hStdOutput", w.HANDLE), ("hStdError", w.HANDLE),
    ]


class StartupInfoEx(c.Structure):
    _fields_ = [("startup", StartupInfo), ("attributes", c.c_void_p)]


class ProcessInfo(c.Structure):
    _fields_ = [
        ("process", w.HANDLE), ("thread", w.HANDLE),
        ("pid", w.DWORD), ("tid", w.DWORD),
    ]


class Capabilities(c.Structure):
    _fields_ = [
        ("sid", c.c_void_p), ("capabilities", c.c_void_p),
        ("count", w.DWORD), ("reserved", w.DWORD),
    ]


userenv.CreateAppContainerProfile.argtypes = [
    w.LPCWSTR, w.LPCWSTR, w.LPCWSTR, c.c_void_p, w.DWORD, c.POINTER(c.c_void_p),
]
userenv.CreateAppContainerProfile.restype = w.LONG
userenv.DeleteAppContainerProfile.argtypes = [w.LPCWSTR]
userenv.DeleteAppContainerProfile.restype = w.LONG
userenv.GetAppContainerFolderPath.argtypes = [w.LPCWSTR, c.POINTER(w.LPWSTR)]
userenv.GetAppContainerFolderPath.restype = w.LONG
ole32.CoTaskMemFree.argtypes = [c.c_void_p]
advapi.ConvertSidToStringSidW.argtypes = [c.c_void_p, c.POINTER(w.LPWSTR)]
advapi.ConvertSidToStringSidW.restype = w.BOOL
advapi.FreeSid.argtypes = [c.c_void_p]
advapi.FreeSid.restype = c.c_void_p
advapi.OpenProcessToken.argtypes = [w.HANDLE, w.DWORD, c.POINTER(w.HANDLE)]
advapi.GetTokenInformation.argtypes = [
    w.HANDLE, c.c_int, c.c_void_p, w.DWORD, c.POINTER(w.DWORD),
]
kernel.InitializeProcThreadAttributeList.argtypes = [
    c.c_void_p, w.DWORD, w.DWORD, c.POINTER(c.c_size_t),
]
kernel.UpdateProcThreadAttribute.argtypes = [
    c.c_void_p, w.DWORD, c.c_size_t, c.c_void_p, c.c_size_t, c.c_void_p, c.c_void_p,
]
kernel.DeleteProcThreadAttributeList.argtypes = [c.c_void_p]
kernel.CreateProcessW.argtypes = [
    w.LPCWSTR, w.LPWSTR, c.c_void_p, c.c_void_p, w.BOOL, w.DWORD,
    c.c_void_p, w.LPCWSTR, c.POINTER(StartupInfoEx), c.POINTER(ProcessInfo),
]
kernel.CreateProcessW.restype = w.BOOL
kernel.ResumeThread.argtypes = [w.HANDLE]
kernel.ResumeThread.restype = w.DWORD
kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
kernel.GetExitCodeProcess.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
kernel.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
kernel.CloseHandle.argtypes = [w.HANDLE]
kernel.LocalFree.argtypes = [c.c_void_p]


def checked(result):
    if not result:
        raise c.WinError(c.get_last_error())


def token_dword(token, information_class):
    value = w.DWORD()
    required = w.DWORD()
    checked(advapi.GetTokenInformation(
        token, information_class, c.byref(value), c.sizeof(value), c.byref(required),
    ))
    return value.value


profile_name = f"SinyPhase3Offline{RUN}"
profile_sid = c.c_void_p()
process = ProcessInfo()
attributes = None
profile_created = False
container_output = None
record = {
    "run": RUN, "profile_name": profile_name,
    "network_capabilities_requested": 0,
    "source_sha": subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True,
    ).strip(),
    "probe_sha256": hashlib.sha256(
        (ROOT / "crates/siny/examples/native_latency.rs").read_bytes(),
    ).hexdigest(),
    "runner_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
    "shared_host_network_changed": False,
    "stage": str(STAGE),
    "timeout": False,
    "step": "create-profile",
}
try:
    status = userenv.CreateAppContainerProfile(
        profile_name, profile_name, "Siny synthetic offline acceptance", None, 0,
        c.byref(profile_sid),
    )
    if status != 0:
        raise OSError(f"CreateAppContainerProfile HRESULT {status & 0xffffffff:#x}")
    profile_created = True
    sid_text = w.LPWSTR()
    checked(advapi.ConvertSidToStringSidW(profile_sid, c.byref(sid_text)))
    sid = sid_text.value
    kernel.LocalFree(c.cast(sid_text, c.c_void_p))
    folder = w.LPWSTR()
    status = userenv.GetAppContainerFolderPath(sid, c.byref(folder))
    if status != 0:
        raise OSError(f"GetAppContainerFolderPath HRESULT {status & 0xffffffff:#x}")
    try:
        container_output = Path(folder.value) / "LocalState"
    finally:
        ole32.CoTaskMemFree(c.cast(folder, c.c_void_p))
    container_output.mkdir(exist_ok=True)
    record["container_output_directory"] = str(container_output)
    STAGE.mkdir()
    with (STAGE / "acl.log").open("w", encoding="utf-8") as log:
        subprocess.run(
            ["icacls", str(STAGE), "/grant", f"*{sid}:(OI)(CI)RX", "/Q"],
            stdout=log, stderr=log, check=True, creationflags=subprocess.CREATE_NO_WINDOW,
        )
    executable = STAGE / "native_latency.exe"
    shutil.copyfile(args.program.resolve(), executable)
    record["binary_sha256"] = hashlib.sha256(executable.read_bytes()).hexdigest()
    # A dedicated copy receives the container ACL. Original model permissions stay intact.
    for variable, model in (
        ("SINY_TEST_KOKORO", "kokoro-multi-lang-v1_0"),
        ("SINY_TEST_ASR", "sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17"),
    ):
        record["step"] = f"copy-{model}"
        shutil.copytree(Path(os.environ.get(variable, ROOT / ".test-model" / model)), STAGE / model)
    print(f"Prepared isolated model copy in {STAGE}", flush=True)
    size = c.c_size_t()
    kernel.InitializeProcThreadAttributeList(None, 1, 0, c.byref(size))
    attributes = c.create_string_buffer(size.value)
    checked(kernel.InitializeProcThreadAttributeList(attributes, 1, 0, c.byref(size)))
    security = Capabilities(profile_sid, None, 0, 0)
    checked(kernel.UpdateProcThreadAttribute(
        attributes, 0, 0x20009, c.byref(security), c.sizeof(security), None, None,
    ))
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen(2)
        port = listener.getsockname()[1]
        with socket.create_connection(("127.0.0.1", port), timeout=2):
            accepted, _ = listener.accept()
            accepted.close()
        record["host_listener_reachable"] = True
        record["host_listener_check_scope"] = "Host setup connection before the isolated child starts"
        environment = {
            "SystemRoot": os.environ["SystemRoot"],
            "LOCALAPPDATA": str(container_output.parent),
            "TEMP": str(container_output), "TMP": str(container_output),
            "SINY_TEST_KOKORO": str(STAGE / "kokoro-multi-lang-v1_0"),
            "SINY_TEST_ASR": str(STAGE / "sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17"),
            "SINY_TIMING_OUTPUT": str(container_output / "offline.trace"),
            "SINY_OFFLINE_PROBE_PORT": str(port),
        }
        environment_block = c.create_unicode_buffer(
            "\0".join(f"{key}={value}" for key, value in sorted(environment.items())) + "\0\0",
        )
        record["environment_keys"] = sorted(environment)
        report_path = container_output / "offline.toml"
        command = c.create_unicode_buffer(subprocess.list2cmdline([
            str(executable), "offline", "2", "corpus", "none", "1", str(report_path),
        ]))
        with (STAGE / "offline.log").open("wb") as log, open(os.devnull, "rb") as null_input:
            output_handle = msvcrt.get_osfhandle(log.fileno())
            input_handle = msvcrt.get_osfhandle(null_input.fileno())
            os.set_handle_inheritable(output_handle, True)
            os.set_handle_inheritable(input_handle, True)
            startup = StartupInfoEx()
            startup.startup.cb = c.sizeof(startup)
            startup.startup.dwFlags = 0x100
            startup.startup.hStdOutput = output_handle
            startup.startup.hStdError = output_handle
            startup.startup.hStdInput = input_handle
            startup.attributes = c.cast(attributes, c.c_void_p)
            try:
                record["step"] = "create-process"
                checked(kernel.CreateProcessW(
                    str(executable), command, None, None, True,
                    0x08000000 | 0x00080000 | 0x00000400 | 0x00000004,
                    environment_block, str(STAGE), c.byref(startup), c.byref(process),
                ))
            finally:
                os.set_handle_inheritable(output_handle, False)
                os.set_handle_inheritable(input_handle, False)
            record["pid"] = process.pid
            record["command"] = command.value
            record["step"] = "verify-token"
            token = w.HANDLE()
            checked(advapi.OpenProcessToken(process.process, 8, c.byref(token)))
            try:
                record["token_is_appcontainer"] = token_dword(token, 29)
                required = w.DWORD()
                advapi.GetTokenInformation(token, 30, None, 0, c.byref(required))
                capabilities = c.create_string_buffer(required.value)
                checked(advapi.GetTokenInformation(
                    token, 30, capabilities, required.value, c.byref(required),
                ))
                record["token_capability_count"] = w.DWORD.from_buffer(capabilities).value
            finally:
                kernel.CloseHandle(token)
            if record["token_is_appcontainer"] != 1 or record["token_capability_count"] != 0:
                raise RuntimeError("The process token did not establish the requested isolation")
            print("Confirmed AppContainer token with zero capabilities", flush=True)
            started = time.monotonic()
            record["step"] = "run-corpus"
            if kernel.ResumeThread(process.thread) == 0xffffffff:
                raise c.WinError(c.get_last_error())
            while kernel.WaitForSingleObject(process.process, 1000) == 258:
                if time.monotonic() - started > 300:
                    record["timeout"] = True
                    kernel.TerminateProcess(process.process, 124)
                    kernel.WaitForSingleObject(process.process, 10000)
                    break
            record["wall_s"] = time.monotonic() - started
            exit_code = w.DWORD()
            checked(kernel.GetExitCodeProcess(process.process, c.byref(exit_code)))
            record["returncode"] = exit_code.value
        listener.settimeout(0.1)
        try:
            unexpected, _ = listener.accept()
        except socket.timeout:
            record["listener_received_child_connection"] = False
        else:
            unexpected.close()
            record["listener_received_child_connection"] = True
        listener.settimeout(2)
        with socket.create_connection(("127.0.0.1", port), timeout=2):
            accepted, _ = listener.accept()
            accepted.close()
        record["host_listener_reachable_after_child"] = True
        if report_path.exists():
            record["report"] = tomllib.loads(report_path.read_text(encoding="utf-8"))
        record["isolation_basis"] = (
            "Actual AppContainer token with zero capabilities, a fresh profile without "
            "loopback exemption, and a blocked child probe against a listener reachable "
            "from the host before and after execution. Timeout alone is insufficient."
        )
        record["passed"] = (
            record["returncode"] == 0
            and not record["timeout"]
            and not record.get("report", {}).get("failure")
            and record["token_is_appcontainer"] == 1
            and record["token_capability_count"] == 0
            and record["host_listener_reachable_after_child"]
            and not record["listener_received_child_connection"]
            and record.get("report", {}).get("network_probe_blocked") is True
            and len(record.get("report", {}).get("numbers", [])) == 14
            and all(row["normalization_matches"] for row in record["report"]["numbers"])
        )
except Exception as error:
    record["error"] = str(error)
    record["passed"] = False
finally:
    if process.process:
        if kernel.WaitForSingleObject(process.process, 0) == 258:
            kernel.TerminateProcess(process.process, 125)
            kernel.WaitForSingleObject(process.process, 10000)
        kernel.CloseHandle(process.thread)
        kernel.CloseHandle(process.process)
    if attributes is not None:
        kernel.DeleteProcThreadAttributeList(attributes)
    if container_output is not None and STAGE.exists():
        try:
            for name in ("offline.toml", "offline.trace"):
                source = container_output / name
                if source.exists():
                    shutil.copyfile(source, STAGE / name)
        except OSError as error:
            record["evidence_copy_error"] = str(error)
            record["passed"] = False
    if profile_sid:
        advapi.FreeSid(profile_sid)
    if profile_created:
        record["profile_cleanup_hresult"] = userenv.DeleteAppContainerProfile(profile_name)
        if record["profile_cleanup_hresult"] != 0:
            record["passed"] = False
    result_path = OUT / f"offline-{RUN}.json"
    result_path.write_text(json.dumps(record, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps({key: value for key, value in record.items() if key != "report"}), flush=True)
raise SystemExit(0 if record.get("passed") else 1)
