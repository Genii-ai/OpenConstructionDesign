"""Download only the DDC CLI from a pinned upstream release. Python 3.9+."""
import argparse
import hashlib
import os
from pathlib import Path, PurePosixPath
import platform
import shutil
import sys
import tarfile
import tempfile
from urllib.request import urlopen
import zipfile

RELEASE = "v1.7.3"
BASE = "https://github.com/datadrivenconstruction/OpenConstructionDesign/releases/download/"
PLATFORMS = {
    ("Darwin", "arm64"): ("macos-arm64-beta.tar.gz", "f6d5c98ab6acb5c6a3de425b9eb6c40fffef409d84c0e5e359af0ef0225fcee0"),
    ("Darwin", "x86_64"): ("macos-x64-beta.tar.gz", "9bcf763ac1884bc1482dbf069937ee991575a51d1eaeb0d0525b9e3d01e914bf"),
    ("Linux", "arm64"): ("linux-arm64-beta.tar.gz", "9a1d5a7e7b39efbf216cbd95cb4b1e7ac23bdcfcba82961bc5d7f83292717e2e"),
    ("Linux", "x86_64"): ("linux-x64.tar.gz", "5540dca4fcd2c682ebfc9c5f79779231b42ae24cc3b1afdabce28b1b1a151a04"),
    ("Windows", "x86_64"): ("windows-x64.zip", "480f42407a0ff1dba81f45e523ef2fdaeb2144caeea6980634c6acdac2b6f75d"),
}
MAX_BYTES = 300 * 1024 * 1024

def digest(file):
    with file.open("rb") as f:
        h = hashlib.sha256()
        for chunk in iter(lambda: f.read(1024*1024), b""):
            h.update(chunk)
    return h.hexdigest()

def artifact():
    arch = {"AMD64": "x86_64", "aarch64": "arm64"}.get(platform.machine(), platform.machine())
    osname = platform.system()
    if (osname, arch) not in PLATFORMS:
        raise ValueError("Unsupported OS/architecture; build the CLI using docs/BUILDING.md")
    suffix, checksum = PLATFORMS[osname, arch]
    return f"OpenConstructionDesign-{RELEASE}-{suffix}", checksum, ("ddc.exe" if osname == "Windows" else "ddc")

def extract(archive, exe, target):
    if zipfile.is_zipfile(archive):
        with zipfile.ZipFile(archive) as z:
            matches = [i for i in z.infolist() if not i.is_dir() and PurePosixPath(i.filename).name == exe]
            if len(matches) != 1 or not 0 < matches[0].file_size <= MAX_BYTES or (matches[0].external_attr >> 16) & 0o170000 == 0o120000:
                raise ValueError("Unexpected ZIP executable")
            with z.open(matches[0]) as src, target.open("xb") as dst:
                shutil.copyfileobj(src, dst)
    else:
        with tarfile.open(archive, "r:gz") as z:
            matches = [i for i in z if PurePosixPath(i.name).name == exe]
            if len(matches) != 1 or not matches[0].isfile() or not 0 < matches[0].size <= MAX_BYTES:
                raise ValueError("Unexpected tar executable")
            with z.extractfile(matches[0]) as src, target.open("xb") as dst:
                shutil.copyfileobj(src, dst)
    target.chmod(0o700)

def download(url, target):
    with urlopen(url, timeout=60) as response, target.open("xb") as f:
        n = 0
        for chunk in iter(lambda: response.read(1024*1024), b""):
            n += len(chunk)
            if n > MAX_BYTES:
                raise ValueError("Release download exceeds size limit")
            f.write(chunk)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dest", type=Path, required=True, help="New directory outside all project repositories")
    parser.add_argument("--archive", type=Path, help="Use an already downloaded archive, still verified")
    args = parser.parse_args()
    name, checksum, exe = artifact()
    if args.dest.exists() or args.dest.is_symlink():
        raise ValueError("Destination already exists; no files replaced")
    with tempfile.TemporaryDirectory(prefix="ddc-install-") as tmp:
        archive = args.archive
        if archive is None:
            archive = Path(tmp) / name
            download(f"{BASE}{RELEASE}/{name}", archive)
        if digest(archive) != checksum:
            raise ValueError("SHA-256 mismatch; not installed")
        args.dest.mkdir(mode=0o700, parents=True, exist_ok=False)
        extract(archive, exe, args.dest / exe)
        print((args.dest / exe).resolve())

if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, tarfile.TarError, zipfile.BadZipFile) as exc:
        sys.exit(f"Setup stopped: {exc}")
