import contextlib
import gzip
import hashlib
import io
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest

from compare_logits import compare, describe, main, read_logits


class LogitComparisonTests(unittest.TestCase):
    def test_identical_values(self):
        result = compare([1.0, 2.0, 3.0], [1.0, 2.0, 3.0])
        self.assertEqual(result["rmse"], 0)
        self.assertEqual(result["kl_reference_to_candidate_nats"], 0)
        self.assertEqual(result["total_variation"], 0)
        self.assertTrue(result["argmax_agrees"])

    def test_constant_shift_does_not_change_probabilities(self):
        result = compare([1.0, 2.0, 3.0], [101.0, 102.0, 103.0])
        self.assertEqual(result["rmse"], 100)
        self.assertEqual(result["centered_rmse"], 0)
        self.assertAlmostEqual(result["kl_reference_to_candidate_nats"], 0)
        self.assertAlmostEqual(result["total_variation"], 0)

    def test_wrong_distribution_can_keep_the_same_argmax(self):
        result = compare([0.0, 10.0], [0.0, 0.1])
        self.assertTrue(result["argmax_agrees"])
        self.assertGreater(result["kl_reference_to_candidate_nats"], 0.6)
        self.assertGreater(result["total_variation"], 0.4)

    def test_extreme_values_remain_finite(self):
        result = compare([3e38, -3e38], [-3e38, 3e38])
        self.assertFalse(result["argmax_agrees"])
        self.assertEqual(result["total_variation"], 1)
        json.dumps(result, allow_nan=False)

    def test_empty_mismatched_and_nonfinite_values_are_rejected(self):
        for reference, candidate in [([], []), ([1.0], [1.0, 2.0]), ([float("nan")], [1.0]), ([1.0], [float("inf")])]:
            with self.subTest(reference=reference, candidate=candidate):
                with self.assertRaises(ValueError):
                    compare(reference, candidate)

    def test_raw_gzip_and_archive_collision(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "raw.bin"
            raw = struct.pack("<3f", 1, 2, 3)
            source.write_bytes(raw)
            data, values = read_logits(source)
            self.assertEqual(list(values), [1, 2, 3])
            metadata = describe(source, data, values, root)
            archived = Path(metadata["archive"])
            self.assertEqual(read_logits(archived), (data, values))
            self.assertEqual(describe(source, data, values, root), metadata)
            with self.assertRaises(ValueError):
                describe(source, struct.pack("<3f", 4, 5, 6), values, root)
            self.assertEqual(gzip.decompress(archived.read_bytes()), raw)

    def test_malformed_files_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "invalid.bin"
            for raw in [b"", b"abc", struct.pack("<f", float("nan")), struct.pack("<f", float("inf"))]:
                path.write_bytes(raw)
                with self.assertRaises(ValueError):
                    read_logits(path)

    def test_saved_mixed_backend_discrepancy(self):
        evidence = Path(__file__).with_name("evidence")
        reference_raw, reference = read_logits(evidence / "prima-logits-cuda_solo.bin.gz")
        bad_raw, bad = read_logits(evidence / "prima-logits-cuda_metal-base.bin.gz")
        healthy_raw, healthy = read_logits(evidence / "prima-logits-cuda_metal-base_repeat1.bin.gz")
        manifest = json.loads((evidence / "windows-mac-2026-12-04.json").read_text())["correctness_investigation"]
        for raw, expected in [(reference_raw, manifest["reference_sha256"]), (bad_raw, manifest["bad_mixed_run"]["sha256"]), (healthy_raw, manifest["healthy_mixed_repeat"]["sha256"])]:
            self.assertEqual(hashlib.sha256(raw).hexdigest(), expected)
        rejected, accepted = compare(reference, bad), compare(reference, healthy)
        self.assertTrue(rejected["argmax_agrees"])
        self.assertGreater(rejected["kl_reference_to_candidate_nats"], 0.75)
        self.assertLess(accepted["kl_reference_to_candidate_nats"], 0.002)
        self.assertEqual(rejected["value_count"], 152064)

    def test_recorded_rig_cli_validation_without_network(self):
        script = Path(__file__).with_name("windows_mac_correctness.py")
        command = [sys.executable, "-B", str(script)]
        help_result = subprocess.run(command + ["--help"], capture_output=True, text=True, timeout=10)
        self.assertEqual(help_result.returncode, 0)
        self.assertIn("--head-delay", help_result.stdout)
        for arguments in [["--head-delay", "nan"], ["--head-delay", "-1"], ["--repeat", "0"], ["--max-kl", "nan"], ["--max-kl", "inf"], ["--max-kl", "-1"]]:
            with self.subTest(arguments=arguments):
                result = subprocess.run(command + arguments, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 2)

    def test_cli_threshold_exit_code(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            reference, candidate = root / "reference.bin", root / "candidate.bin"
            reference.write_bytes(struct.pack("<2f", 0, 10))
            candidate.write_bytes(struct.pack("<2f", 0, 0.1))
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                self.assertEqual(main([str(reference), str(candidate), "--max-kl", "0.01"]), 1)
            self.assertFalse(json.loads(output.getvalue())["comparisons"][0]["within_kl_limit"])
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(main([str(reference), str(reference), "--max-kl", "0"]), 0)
            for limit in ["nan", "inf", "-1"]:
                with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as raised:
                    main([str(reference), str(candidate), "--max-kl", limit])
                self.assertEqual(raised.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
