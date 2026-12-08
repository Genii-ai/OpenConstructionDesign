"""No AI or network: exercised with the macOS CLI on a fictional model."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
def require(ok, what):
    if not ok:
        raise RuntimeError(what)
def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()
def execute(binary, cwd, *args, sandbox=None, allow_fail=False):
    cmd = (["/usr/bin/sandbox-exec", "-f", str(sandbox)] if sandbox else []) + [str(binary), *args]
    # Provide no provider credentials or host-specific shell configuration.
    env = {k: os.environ[k] for k in ("PATH", "SYSTEMROOT", "WINDIR", "TMP", "TEMP", "TMPDIR") if k in os.environ}
    env.update(HOME=str(cwd), XDG_CONFIG_HOME=str(cwd), APPDATA=str(cwd), LOCALAPPDATA=str(cwd))
    out = subprocess.run(cmd, cwd=cwd, env=env, text=True, capture_output=True, timeout=90)
    require((out.returncode != 0 if allow_fail else out.returncode == 0), f"Unexpected exit for {args[0]}: {out.stdout} {out.stderr}")
    return out.stdout
def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--ddc", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path, help="New empty scratch directory, not a project folder")
    p.add_argument("--mac-sandbox", type=Path, help="Optional local macOS sandbox profile")
    a = p.parse_args()
    binary, out = a.ddc.resolve(strict=True), a.out.absolute()
    require(not a.out.is_symlink(), "Output may not be a symlink")
    out.mkdir(parents=True, exist_ok=False, mode=0o700)
    def d(*args, **kw):
        return execute(binary, out, *args, sandbox=a.mac_sandbox, **kw)
    version = d("--version").strip()
    require(version == "ddc 1.7.3", "This smoke test is pinned to DDC 1.7.3")
    d("new", "source.ddc", "--levels", "1")
    source = out / "source.ddc"
    before = sha(source)
    wall = (ROOT/"wall.json").read_text()
    row = json.loads(d("tool", "create_elements", wall, "--project", "source.ddc", "--out", "draft.ddc", "--json"))
    require(row["saved"] and row["result"]["changes"] == {"created": 1, "changed": 0, "deleted": 0}, "Unexpected edit receipt")
    d("tool", "create_elements", wall, "--project", "source.ddc", "--out", "source.ddc", "--json", allow_fail=True)
    draft_before = sha(out / "draft.ddc")
    d("tool", "create_elements", wall, "--project", "source.ddc", "--out", "draft.ddc", "--json", allow_fail=True)
    require(draft_before == sha(out / "draft.ddc"), "Existing draft overwritten")
    query = json.loads(d("tool", "query_elements", '{"filter":"category=wall"}', "--project", "draft.ddc", "--json"))
    require(query["result"]["total"] == 1, "Expected one wall in draft")
    d("open", "draft.ddc", "--export", "ifc4", "draft.ifc")
    info = json.loads(d("info", "draft.ifc", "--json"))
    require(info["counts"]["wall"] == 1 and info["units"]["length"] == "m" and info["warnings_total"] == 0, "IFC readback mismatch")
    require(info["bbox"]["size"][0] == 5.0 and info["bbox"]["size"][2] == 3.0, "IFC dimensions differ")
    require(before == sha(source), "Original is not byte-identical")
    result = {"result":"pass","fixture":"synthetic","cli":version,"ifc":"IFC4","wall_count":1,
              "wall_length_m":5,"source_unchanged":True,"overwrite_rejected":True,
              "absolute_proof":"Only the fictional dimensions and count were tested"}
    (out / "receipt.json").write_text(json.dumps(result, indent=2)+"\n")
    print(json.dumps(result, indent=2))

if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, KeyError, subprocess.TimeoutExpired) as exc:
        sys.exit(f"Smoke test stopped: {exc}")
