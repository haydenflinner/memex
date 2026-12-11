import argparse
import array
import gzip
import hashlib
import json
import math
from pathlib import Path
import sys


def read_logits(path):
    raw = gzip.decompress(path.read_bytes()) if path.suffix == ".gz" else path.read_bytes()
    if not raw or len(raw) % 4:
        raise ValueError(f"Expected a nonempty sequence of little-endian F32 values: {path}")
    values = array.array("f", raw)
    if sys.byteorder != "little":
        values.byteswap()
    if not all(math.isfinite(value) for value in values):
        raise ValueError(f"Logits contain a nonfinite value: {path}")
    return raw, values


def log_probabilities(values):
    maximum = max(values)
    normalizer = math.log(math.fsum(math.exp(value - maximum) for value in values))
    return [value - maximum - normalizer for value in values]


def compare(reference, candidate):
    if not reference or len(reference) != len(candidate):
        raise ValueError("Reference and candidate must have the same nonzero value count.")
    if not all(math.isfinite(value) for values in (reference, candidate) for value in values):
        raise ValueError("Logits must contain only finite values.")
    p_log, q_log = log_probabilities(reference), log_probabilities(candidate)
    differences = [x - y for x, y in zip(reference, candidate)]
    mean = math.fsum(differences) / len(differences)
    p_argmax = max(range(len(reference)), key=reference.__getitem__)
    q_argmax = max(range(len(candidate)), key=candidate.__getitem__)
    return {
        "value_count": len(reference),
        "rmse": math.sqrt(math.fsum(value * value for value in differences) / len(differences)),
        "centered_rmse": math.sqrt(math.fsum((value - mean) ** 2 for value in differences) / len(differences)),
        "maximum_absolute_difference": max(map(abs, differences)),
        "kl_reference_to_candidate_nats": max(0.0, math.fsum(math.exp(p) * (p - q) for p, q in zip(p_log, q_log))),
        "total_variation": math.fsum(abs(math.exp(p) - math.exp(q)) for p, q in zip(p_log, q_log)) / 2,
        "reference_argmax": p_argmax,
        "candidate_argmax": q_argmax,
        "argmax_agrees": p_argmax == q_argmax,
        "reference_argmax_probability": math.exp(p_log[p_argmax]),
        "candidate_probability_of_reference_argmax": math.exp(q_log[p_argmax]),
    }


def describe(path, raw, values, archive_dir):
    result = {"path": str(path), "value_count": len(values), "sha256": hashlib.sha256(raw).hexdigest()}
    if archive_dir is not None:
        target = archive_dir / (path.name if path.suffix == ".gz" else path.name + ".gz")
        if target.exists():
            if gzip.decompress(target.read_bytes()) != raw:
                raise ValueError(f"Archive already contains different data: {target}")
        else:
            target.write_bytes(gzip.compress(raw, mtime=0))
        result["archive"] = str(target)
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(description="Compare raw little-endian F32 logits. Gzip input is also accepted.")
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidates", type=Path, nargs="+")
    parser.add_argument("--max-kl", type=float, help="Exit with code 1 if KL(reference || candidate) exceeds this limit in nats.")
    parser.add_argument("--archive-dir", type=Path, help="Preserve inputs as gzip files in this existing directory. Different data never replaces an existing file.")
    args = parser.parse_args(argv)
    if args.max_kl is not None and (not math.isfinite(args.max_kl) or args.max_kl < 0):
        parser.error("--max-kl must be finite and nonnegative.")
    if args.archive_dir is not None and not args.archive_dir.is_dir():
        parser.error("--archive-dir must name an existing directory.")
    try:
        raw, reference = read_logits(args.reference)
        result = {"reference": describe(args.reference, raw, reference, args.archive_dir), "max_kl_nats": args.max_kl, "comparisons": []}
        for path in args.candidates:
            raw, candidate = read_logits(path)
            metrics = compare(reference, candidate)
            within_limit = None if args.max_kl is None else metrics["kl_reference_to_candidate_nats"] <= args.max_kl
            result["comparisons"].append({"candidate": describe(path, raw, candidate, args.archive_dir), **metrics, "within_kl_limit": within_limit})
    except (OSError, ValueError, EOFError) as error:
        parser.error(str(error))
    print(json.dumps(result, indent=2, allow_nan=False))
    return int(any(item["within_kl_limit"] is False for item in result["comparisons"]))


if __name__ == "__main__":
    sys.exit(main())
