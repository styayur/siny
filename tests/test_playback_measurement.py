# SPDX-License-Identifier: AGPL-3.0-only
"""Exercise the real onset loop without importing or opening audio/GUI devices."""
import ast
from contextlib import nullcontext
from pathlib import Path
from types import SimpleNamespace
import unittest


class ImmediateExecutor:
    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False

    def submit(self, function, *args):
        value = function(*args)
        return SimpleNamespace(done=lambda: True, result=lambda: value)


class Clock:
    def __init__(self):
        self.value = 0

    def perf_counter(self):
        self.value += 1
        return self.value


class Recorder:
    def __init__(self, signals):
        self.signals = iter([0.0] * 15 + signals)

    def record(self, numframes):
        assert numframes == 960
        return next(self.signals, 0.0)


def load_onset():
    # Load the production function without the platform-specific module imports.
    path = Path(__file__).resolve().parents[1] / "scripts" / "measure_playback.py"
    tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
    function = next(node for node in tree.body
                    if isinstance(node, ast.FunctionDef) and node.name == "playback_onset")
    clock = Clock()
    namespace = {
        "rms": lambda samples: samples,
        "time": clock,
        "fixture_clipboard": lambda _: nullcontext(),
        "ThreadPoolExecutor": lambda **_: ImmediateExecutor(),
        "hotkey": lambda callback: callback((clock.perf_counter(), 123456)),
    }
    exec(compile(ast.Module(body=[function], type_ignores=[]), str(path), "exec"), namespace)
    return namespace["playback_onset"]


class PlaybackMeasurementTests(unittest.TestCase):
    def test_timeout_retains_short_signal_without_relaxing_three_block_rule(self):
        observation = {}
        with self.assertRaises(TimeoutError):
            load_onset()(Recorder([0.005, 0.004, 0.0, 0.001]), "text", observation, "cold")
        self.assertTrue(observation["coldTimedOut"])
        self.assertEqual(observation["coldPeakRms"], 0.005)
        self.assertEqual(observation["coldMaxConsecutiveAboveThreshold"], 2)
        self.assertGreater(observation["coldBlocksObserved"], 4)
        self.assertEqual(observation["coldThresholdRms"], 0.002)

    def test_success_still_requires_three_consecutive_blocks(self):
        observation = {}
        elapsed = load_onset()(
            Recorder([0.003, 0.0, 0.003, 0.004, 0.005]), "text", observation, "warm")
        self.assertGreater(elapsed, 0)
        self.assertEqual(observation["warmBlocksObserved"], 5)
        self.assertEqual(observation["warmMaxConsecutiveAboveThreshold"], 3)
        self.assertEqual(observation["warmPeakRms"], 0.005)
        self.assertNotIn("warmTimedOut", observation)


if __name__ == "__main__":
    unittest.main()
