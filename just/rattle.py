"""Run the pinned snek on standalone Rattle crates and ports inside Cargo crates."""

import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from contextlib import ExitStack


def discover():
    # Match the files snek hashes, including new files before git add.
    paths = subprocess.check_output(
        ["git", "ls-files", "-coz", "--exclude-standard", "--", "rattle/", "kodecs-*"]
    )
    files = [Path(os.fsdecode(p)) for p in paths.split(b"\0") if p]
    manifests = {p.parent for p in files if p.name == "snek.toml" and p.is_file()}
    for path in files:
        if path.suffix == ".rt" and path.is_file() and manifests.isdisjoint(path.parents):
            sys.exit(f"{path} needs a crate snek.toml")
    return files, {
        crate: tomllib.loads((crate / "snek.toml").read_text(encoding="utf-8"))
        for crate in sorted(manifests)
    }


def location(path):
    # snek permits a single crates_dir and Rust identifiers as crate names.
    top, *rest = path.parts
    if top == "rattle":
        return path
    return Path("rattle", top.replace("-", "_"), *rest)


def workspace(files, crates, cleanup):
    # Preserve the native rattle/ paths (and therefore their source hashes).
    # Only mixed layouts need a temporary Git tree for snek's git ls-files.
    ports = {p.parts[0] for p in crates if p.parts[0] != "rattle"}
    if not ports:
        return Path(".")
    root = Path(cleanup.enter_context(tempfile.TemporaryDirectory()))
    subprocess.run(["git", "init", "--quiet", root], check=True)
    shutil.copyfile("snek.toml", root / "snek.toml")
    for port in ports:
        if location(Path(port)).exists():
            sys.exit(f"{port} conflicts with {location(Path(port))}")
    for path in files:
        if path.parts[0] != "rattle" and path.parts[0] not in ports:
            continue
        if path.is_symlink():
            sys.exit(f"cannot stage a link in a Rattle crate: {path}")
        if path.is_file():
            dest = root / location(path)
            dest.parent.mkdir(parents=True, exist_ok=True)
            with dest.open("xb") as out, path.open("rb") as src:
                shutil.copyfileobj(src, out)
    return root


def update_records(root, crates, files):
    # --write can retire an interpreter answer. Only remove files we staged.
    for crate in crates:
        records = root / location(crate) / "mir"
        if records.exists():
            dest = crate / "mir"
            for old in files:
                if old.parent == dest and old.is_file() and not (records / old.name).exists():
                    old.unlink()
            shutil.copytree(records, dest, dirs_exist_ok=True)


def materialize(root, crates, snek, cleanup):
    packages = {}
    for crate, manifest in crates.items():
        if "rs" not in manifest:
            continue
        staged = root / location(crate)
        package = crate
        if not (crate / "Cargo.toml").is_file():
            if crate.parts[0] == "rattle":
                continue  # Rattle-only dependency, no crates.io archive.
            # A nested module ships inside its enclosing Cargo package. snek
            # requires that manifest alongside the staged translation unit.
            package = Path(crate.parts[0])
            shutil.copyfile(package / "Cargo.toml", staged / "Cargo.toml")
        generated = crate / "src/generated"
        generated.mkdir()  # Never overwrite or clean up somebody else's files.
        cleanup.callback(shutil.rmtree, generated)
        snek("rs", "materialize", location(crate).relative_to("rattle").as_posix())
        if root != Path("."):
            shutil.copytree(staged / "src/generated", generated, dirs_exist_ok=True)
        files = packages.setdefault(package, [])
        files.extend([crate / "snek.toml", crate / "mir/rpkg.sha256", *generated.iterdir()])
    return packages


def verify(packages):
    # Package the local dependency closure together. Cargo can then resolve
    # versions that release-plz has not yet published to crates.io.
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version=1", "--no-deps", "--locked"]
    ))
    members = {
        Path(p["manifest_path"]).parent: p for p in metadata["packages"] if p["publish"] != []
    }
    wanted = {p.resolve(): files for p, files in packages.items()}
    pending = list(wanted)
    selected = {}
    while pending:
        path = pending.pop()
        if path in selected:
            continue
        member = selected[path] = members[path]
        for dep in member["dependencies"]:
            if dep.get("path") and Path(dep["path"]) in members:
                pending.append(Path(dep["path"]))

    with tempfile.TemporaryDirectory() as tmp:
        temp = Path(tmp)
        specs = ["--package=" + p["name"] for p in selected.values()]
        subprocess.run(["cargo", "package", "--allow-dirty", "--no-verify",
                        "--target-dir", temp, *specs], check=True)
        unpacked = temp / "unpacked"
        roots = {}
        for path, member in selected.items():
            name = f"{member['name']}-{member['version']}"
            with tarfile.open(temp / "package" / f"{name}.crate") as archive:
                archive.extractall(unpacked, filter="data")
            roots[path] = unpacked / name
            for file in wanted.get(path, []):
                if (roots[path] / file.resolve().relative_to(path)).read_bytes() != file.read_bytes():
                    sys.exit(f"{name}.crate did not include {file} intact")

        # Resolve siblings from the unpacked archives only. No overrides in
        # the checkout or the package, and no snek or MIR cache during tests.
        config = temp / "siblings.toml"
        config.write_text("[patch.crates-io]\n" + "".join(
            f'{member["name"]}.path = {json.dumps(str(roots[path]))}\n'
            for path, member in selected.items()
        ))
        search = os.pathsep.join(p for p in os.get_exec_path() if not shutil.which("snek", path=p))
        env = dict(os.environ, PATH=search, XDG_CACHE_HOME=str(temp / "cache"),
                   CARGO_TARGET_DIR=str(temp / "target"), RUSTC_WRAPPER="")
        for path in wanted:
            for args in [["fetch"], ["check", "--offline"], ["test", "--offline"]]:
                subprocess.run(["cargo", "--config", config, *args], cwd=roots[path], env=env, check=True)


def run(action, args, cleanup):
    files, crates = discover()
    if not crates:
        if action == "emit":
            sys.exit("no Rattle crates found")
        return
    root = workspace(files, crates, cleanup)

    def snek(*args, **kwargs):
        subprocess.run(["snek", *args], cwd=root, check=True, **kwargs)

    if action == "emit":
        program, out, *options = args
        snek("fetch", program)
        snek("rs", "emit", program, "--out", Path(out).resolve(), *options)
        return

    prover = (platform.system(), platform.machine()) == ("Linux", "x86_64")
    if action == "check":
        # Only an unpublished digest is a cache miss. Authentication, network,
        # stale source records and corrupt objects must all fail the check.
        result = subprocess.run(["snek", "fetch"], cwd=root, stderr=subprocess.PIPE, text=True)
        if result.returncode:
            if not result.stderr.rstrip().endswith("returned HTTP 404"):
                sys.exit(result.stderr)
            print("MIR has not been published yet. Checking locally.", file=sys.stderr)
        elif all("rs" in manifest for manifest in crates.values()):
            return
        # A proof-only library has no published object of its own.
        elif not prover:
            return

    if action in ("check", "prove", "mir-check"):
        if not prover:
            sys.exit("Prove on x86-64 Linux and copy its snek/mir cache (see AGENTS.md)")
        snek("toolchain")
        snek("prove", "--write" if action == "prove" else "--check")
        snek("fetch")
        if action == "prove" and root != Path("."):
            update_records(root, crates, files)
    elif action == "mir-upload":
        snek("upload")
    elif action == "mir-verify":
        snek("upload", "--check")
        with tempfile.TemporaryDirectory() as cache:
            snek("fetch", env=dict(os.environ, XDG_CACHE_HOME=cache))
    elif action in ("package", "release"):
        snek("fetch")
        if action == "release" and subprocess.check_output(["git", "status", "--porcelain"]):
            sys.exit("Rattle releases require a clean checkout before materialization")
        packages = materialize(root, crates, snek, cleanup)
        if packages:
            if action == "package":
                verify(packages)
            else:
                # Cargo counts even ignored files when the package includes them.
                args.append("--allow-dirty")
    else:
        sys.exit(f"unknown Rattle action: {action}")


if __name__ == "__main__":
    action, *args = sys.argv[1:]
    # Cargo sets this to the package directory, which would override snek's cwd.
    os.environ.pop("CARGO_MANIFEST_DIR", None)
    with ExitStack() as cleanup:
        run(action, args, cleanup)
        if action == "release":
            sys.exit(subprocess.call(args))
