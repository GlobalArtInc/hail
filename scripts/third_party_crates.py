import os
import subprocess
import sys
import tempfile
from pathlib import Path

SHIM = """#!{python} -I
import os
import subprocess
import sys

rustc = os.environ["HAIL_LICENSES_RUSTC"]
host = os.environ["HAIL_LICENSES_HOST"]
arguments = sys.argv[1:]
if arguments == ["-vV"]:
    result = subprocess.run([rustc, "-vV"], stdout=subprocess.PIPE, text=True, check=True)
    lines = result.stdout.splitlines()
    if sum(line.startswith("host: ") for line in lines) != 1:
        sys.exit("rustc -vV printed no single host line")
    sys.stdout.write("".join(("host: " + host if line.startswith("host: ") else line) + "\\n" for line in lines))
    with open(os.environ["HAIL_LICENSES_MARK"], "a", encoding="utf-8") as mark:
        mark.write(host + "\\n")
    sys.exit(0)
if "--target" not in arguments and not any(argument.startswith("--target=") for argument in arguments):
    arguments += ["--target", host]
os.execv(rustc, [rustc] + arguments)
"""


class GraphFailure(Exception):
    pass


def run(command, cwd, environment=None):
    result = subprocess.run(
        command, cwd=cwd, env=environment, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
    )
    if result.returncode != 0:
        raise GraphFailure(f"{' '.join(command)} failed in {cwd}:\n{result.stderr.strip()}")
    return result.stdout


def real_rustc(cwd):
    sysroot = run(["rustc", "--print", "sysroot"], cwd).strip()
    path = Path(sysroot) / "bin" / "rustc"
    if not path.is_file():
        raise GraphFailure(f"no rustc in the sysroot {sysroot}")
    return path


def parse_tree(output):
    found = set()
    for line in output.splitlines():
        if not line.strip():
            continue
        fields = line.split(" ")
        if len(fields) < 2 or not fields[1].startswith("v"):
            raise GraphFailure(f"cargo tree printed an unexpected line: {line}")
        found.add((fields[0], fields[1][1:]))
    return found


def crate_ids(manifest, package, features, platforms, cwd):
    manifest = Path(manifest)
    rustc = real_rustc(cwd)
    found = set()
    with tempfile.TemporaryDirectory(prefix="hail-licenses-") as scratch:
        shim = Path(scratch) / "rustc-host"
        shim.write_text(SHIM.format(python=sys.executable), encoding="utf-8")
        shim.chmod(0o700)
        mark = Path(scratch) / "host-queries"
        for platform in platforms:
            environment = {
                name: value
                for name, value in os.environ.items()
                if name not in ("RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER")
            }
            environment.update(
                {
                    "RUSTC": str(shim),
                    "HAIL_LICENSES_RUSTC": str(rustc),
                    "HAIL_LICENSES_HOST": platform,
                    "HAIL_LICENSES_MARK": str(mark),
                    "CARGO_TARGET_DIR": str(Path(scratch) / f"target-{platform}"),
                }
            )
            if mark.exists():
                mark.unlink()
            command = [
                "cargo",
                "tree",
                "--locked",
                "--manifest-path",
                str(manifest),
                "--package",
                package,
                "--edges",
                "normal",
                "--target",
                platform,
                "--prefix",
                "none",
                "--format",
                "{p}",
            ]
            if features:
                command += ["--features", ",".join(features)]
            output = run(command, cwd, environment)
            queried = mark.read_text(encoding="utf-8").split() if mark.exists() else []
            if not queried or set(queried) != {platform}:
                raise GraphFailure(
                    f"cargo tree did not resolve the host side as {platform}; host queries: {queried}"
                )
            found |= parse_tree(output)
    return found
