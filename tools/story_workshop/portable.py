"""Copy a local CPython distribution's isolated standard library for this Windows kit."""
from pathlib import Path
import shutil
import sys
import zipfile


def assemble(destination):
    src = Path(sys.base_prefix)
    tag = f"python{sys.version_info.major}{sys.version_info.minor}"
    dest = destination.resolve()
    if sys.platform != "win32" or sys.version_info[:2] < (3, 10):
        raise SystemExit("Build with an installed Windows CPython 3.10 or newer")
    dest.mkdir(parents=True, exist_ok=False)
    for name in ("python.exe", "pythonw.exe", tag + ".dll", "python3.dll", "vcruntime140.dll", "vcruntime140_1.dll", "LICENSE.txt"):
        shutil.copy2(src / name, dest / name)
    # No pip, installation hooks, optional TLS stack, native code loader,
    # external modules or site directories. Hashing uses built-in sha256.
    for name in ("_socket", "select", "_bz2", "_lzma", "unicodedata"):
        shutil.copy2(src / "DLLs" / (name + ".pyd"), dest)
    skip = {"site-packages", "__pycache__", "ensurepip", "tkinter", "idlelib", "turtledemo", "venv", "lib2to3",
            "test", "tests", "unittest", "distutils", "ctypes", "pydoc_data", "msilib"}
    root = src / "Lib"
    with zipfile.ZipFile(dest / (tag + ".zip"), "w", zipfile.ZIP_DEFLATED, compresslevel=8) as z:
        for f in sorted(root.rglob("*.py")):
            name = f.relative_to(root)
            if not skip.intersection(name.parts) and f.is_file():
                z.write(f, name.as_posix())
    (dest / (tag + "._pth")).write_text(f"{tag}.zip\n.\n", encoding="ascii")
    (dest / "README.txt").write_text(
        f"CPython {sys.version.split()[0]} for the local Story Lab editor.\n"
        "Original executables with a reduced standard library and local isolated search path.\n"
        "No pip or third-party Python packages required. See LICENSE.txt.\n", encoding="ascii")


if __name__ == "__main__":
    assemble(Path(sys.argv[1]))
