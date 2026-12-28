from pathlib import Path
import hashlib
import sys
import tarfile
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import acceptance_inputs as evidence


class Binding(unittest.TestCase):
    def test_archive_is_checked_against_actual_extracted_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            model = root / "model"
            model.mkdir()
            weights = model / "weights"
            weights.write_bytes(b"reviewed")
            archive = root / "model.tar.bz2"
            with tarfile.open(archive, "w:bz2") as f:
                f.add(model, arcname="model")
            pin = SimpleNamespace(NAME="model", SIZE=archive.stat().st_size,
                                  SHA256=hashlib.sha256(archive.read_bytes()).hexdigest())
            before = evidence.model_input(pin, model, compare_members=True)
            self.assertEqual(before, evidence.model_input(pin, model, compare_members=False))
            weights.write_bytes(b"replaced")
            with self.assertRaisesRegex(ValueError, "differs"):
                evidence.model_input(pin, model, compare_members=True)
            after = evidence.model_input(pin, model, compare_members=False)
            self.assertNotEqual(before, after)

    def test_packaging_refuses_stale_probes_or_retries(self):
        current = dict(commit="abc", run_attempt="2", binaries={"siny": "new"})
        with patch.object(evidence, "snapshot", return_value=current):
            evidence.verify({"inputs": current})
            for stale in ({}, dict(current, commit="other"), dict(current, run_attempt="1"),
                          dict(current, binaries={"siny": "old"})):
                with self.assertRaises(ValueError):
                    evidence.verify({"inputs": stale})
