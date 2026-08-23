#!/usr/bin/env python3
"""Download the pinned Unitree Go2 USD source files with SHA-256 checks."""

from __future__ import annotations

import argparse
import hashlib
import shutil
import sys
import urllib.request
from pathlib import Path


REVISION = "73056f1a1c2563d00937ee6bf1fcfe69aef30a1b"
BASE_URL = (
    "https://huggingface.co/datasets/unitreerobotics/unitree_model/resolve/"
    f"{REVISION}"
)
MODEL_FILES = {
    "Go2/usd/go2.usd": "fd3c8c23c97cea3208fae1ab5eeacba4ffa616fe5f1397be6c7edf4feb93f180",
    "Go2/usd/configuration/go2_description_base.usd": (
        "eeed42fb9e41395c47bc3fac7ff5d58625ac62f44bfa5a09cacebff83229c7a0"
    ),
    "Go2/usd/configuration/go2_description_physics.usd": (
        "43800f436b3533c869f0b7774e5c70bc4291579df70a62263f808fb1a8f05505"
    ),
    "Go2/usd/configuration/go2_description_sensor.usd": (
        "d63cfa5964eb5a72b8e2a02dc89448881497717f21d76b1ec9683a92cb765a16"
    ),
}


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def download_file(relative_path: str, expected_hash: str, output_root: Path, force: bool) -> None:
    destination = output_root / relative_path
    if destination.is_file():
        actual_hash = sha256(destination)
        if actual_hash == expected_hash:
            print(f"Verified: {destination}")
            return
        if not force:
            raise RuntimeError(
                f"Refusing to replace {destination}: SHA-256 is {actual_hash}, "
                "not the pinned source hash. Use --force to replace it."
            )

    destination.parent.mkdir(parents=True, exist_ok=True)
    temporary = destination.with_suffix(destination.suffix + ".part")
    request = urllib.request.Request(
        f"{BASE_URL}/{relative_path}?download=true",
        headers={"User-Agent": "go2-bevy-usd-downloader/1.0"},
    )
    print(f"Downloading: {relative_path}")
    try:
        with urllib.request.urlopen(request, timeout=120) as response:
            with temporary.open("wb") as stream:
                shutil.copyfileobj(response, stream, length=1024 * 1024)
        actual_hash = sha256(temporary)
        if actual_hash != expected_hash:
            raise RuntimeError(
                f"SHA-256 mismatch for {relative_path}: expected {expected_hash}, "
                f"received {actual_hash}"
            )
        temporary.replace(destination)
    finally:
        temporary.unlink(missing_ok=True)


def parse_args() -> argparse.Namespace:
    project_root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output-root",
        type=Path,
        default=project_root / "assets" / "source",
        help="Destination root that will contain Go2/usd (default: assets/source)",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="Replace an existing file whose hash does not match the pinned version",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    try:
        for relative_path, expected_hash in MODEL_FILES.items():
            download_file(relative_path, expected_hash, args.output_root, args.force)
    except (OSError, RuntimeError) as error:
        print(f"ERROR: {error}", file=sys.stderr)
        return 1
    print(f"Go2 USD source is ready under: {args.output_root.resolve()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
