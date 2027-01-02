#!/usr/bin/env python3
"""Makes the volumes of the tests. It needs a Linux with Btrfs and ZFS, as root, and a folder for them.

    make.py FOLDER            btrfs.gz, zfs.gz, their .txt and text.zst, which go in the repository
    make.py --large FOLDER    larger ones, for COW_IMAGES and for `cortes`

Beside each volume there is what Linux sees in it: a line for each file, with what it is, its name, its size
and SHA-256 or where it leads, and when it changed.
"""

import gzip
import hashlib
import os
import pathlib
import random
import struct
import subprocess
import sys

MEGABYTE = 1 << 20
SECTOR = 512


def run(*command):
    subprocess.run([str(part) for part in command], check=True)


def fill(root, scale):
    """Files of all kinds. `scale` is how many lines the texts have."""
    source = random.Random(7)
    text = b"".join(b"line %d of a text that compresses %d\n" % (i, i * i % 97) for i in range(scale))

    def write(name, data):
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    write("hello.txt", b"Hello from Linux\n")
    write("empty", b"")
    write("text.txt", text)
    write("random.bin", source.randbytes(scale * 10 + 1))
    write("Carpeta ñ/€uro.txt", b"x" * 5000)
    piece = min(len(text) // 2, 40000)
    parts = (text[i * 97 : i * 97 + piece] + source.randbytes(piece // 8) + bytes(piece) for i in range(5))
    write("mixed.bin", b"".join(parts))
    write("a:b?.txt", b"name")
    write("Case.txt", b"upper")
    write("case.txt", b"lower")
    for size in (1, 15, 100, 500, 1500, 2047, 2048, 4095, 4096, 4097, 131071, 131072, 131073):
        if size <= len(text):
            write(f"sizes/{size}", text[:size])
    for number in range(scale // 20):
        write(f"many/file number {number:04} of many.txt", b"%d" % number * (number % 50))
    with open(root / "sparse.bin", "wb") as file:
        file.write(b"start")
        file.seek(600_000)
        file.write(b"middle")
        file.truncate(1_000_000)
    (root / "link").symlink_to("hello.txt")
    (root / "folder link").symlink_to("Carpeta ñ")
    (root / "sizes/long link").symlink_to("../" * 3 + "x" * 300 + "/y")
    (root / "absolute").symlink_to("/hello.txt")
    os.link(root / "hello.txt", root / "hard")
    os.mkfifo(root / "pipe")
    os.sync()
    # Over what has already been written.
    with open(root / "text.txt", "r+b") as file:
        file.seek(len(text) // 2 + 1)
        file.write(b"CHANGED IN THE MIDDLE")
    os.utime(root / "hello.txt", ns=(0, 1_234_567_890_123_456_700))


def remove_some(root):
    for path in (root / "many").glob("*7 of*"):
        path.unlink()


def listing(root):
    lines = []
    for folder, folders, files in os.walk(root):
        for name in folders + files:
            path = pathlib.Path(folder, name)
            if path.is_symlink():
                kind, about = "L", os.readlink(path)
            elif path.is_dir():
                kind, about = "D", "-"
            elif path.is_file():
                data = path.read_bytes()
                kind, about = "F", f"{len(data)} {hashlib.sha256(data).hexdigest()}"
            else:
                continue
            # The empty folder where a snapshot has no subvolume has no date: Btrfs says that it is now.
            time = 0 if path.lstat().st_ino == 2 else path.lstat().st_mtime_ns
            lines.append("\t".join((kind, str(path.relative_to(root)), about, str(time))))
    return "".join(line + "\n" for line in sorted(lines))


def blank(path, megabytes):
    path.unlink(missing_ok=True)
    with open(path, "wb") as file:
        file.truncate(megabytes * MEGABYTE)


def pack(image, packed):
    """Only the sectors that are not zeros, each one with its number."""
    with open(image, "rb") as file:
        size = file.seek(0, os.SEEK_END)
        file.seek(0)
        out = [struct.pack("<Q", size)]
        for number in range(size // SECTOR):
            data = file.read(SECTOR)
            if data.count(0) != SECTOR:
                out.append(struct.pack("<Q", number) + data)
    packed.write_bytes(gzip.compress(b"".join(out), 9, mtime=0))


def btrfs(image, text, scale, megabytes, options, mount_options, kinds=()):
    blank(image, megabytes)
    run("mkfs.btrfs", "-q", "-f", "-L", "Btrfs ñ", *options, image)
    place = image.with_suffix(".mounted")
    place.mkdir(exist_ok=True)
    run("mount", "-t", "btrfs", "-o", f"loop,{mount_options}", image, place)
    try:
        fill(place, scale)
        for kind in kinds:
            (place / kind).mkdir()
            run("btrfs", "property", "set", place / kind, "compression", kind)
            fill(place / kind, scale)
        run("btrfs", "subvolume", "create", place / "sub")
        fill(place / "sub", min(scale, 400))
        run("btrfs", "subvolume", "create", place / "sub/inner")
        (place / "sub/inner/f").write_bytes(b"in")
        # It says that it has `inner`, and it does not.
        run("btrfs", "subvolume", "snapshot", "-r", place / "sub", place / "sub/snap")
        remove_some(place / "sub")
        remove_some(place)
        plain = place / "no sums"
        plain.mkdir()
        run("chattr", "+C", plain)
        (plain / "file").write_bytes(b"without checksums" * 1000)
        with open(place / "reserved", "wb") as file:
            os.posix_fallocate(file.fileno(), 0, 300_000)
        os.sync()
        text.write_text(listing(place), "utf-8")
    finally:
        run("umount", place)
        place.rmdir()


def zfs(image, text, scale, megabytes, options, mirror=None, datasets=(), children=True):
    name = "test_" + image.stem.replace("-", "_")
    place = image.with_suffix(".mounted").absolute()
    disks = [image, mirror] if mirror else [image]
    for disk in disks:
        blank(disk, megabytes)
    disks = ["mirror", *(disk.absolute() for disk in disks)] if mirror else [image.absolute()]
    run("zpool", "create", "-f", "-O", "atime=off", "-m", place, *options, name, *disks)
    try:
        fill(place, scale)
        for dataset, settings in datasets:
            run("zfs", "create", *settings, f"{name}/{dataset}")
            fill(place / dataset, scale)
        if children:
            run("zfs", "create", f"{name}/home")
            run("zfs", "create", f"{name}/home/ana")
            fill(place / "home/ana", min(scale, 400))
            run("zfs", "create", "-V", "8M", f"{name}/disk")
        run("zfs", "snapshot", f"{name}@before")
        remove_some(place)
        run("zpool", "sync")
        text.write_text(listing(place), "utf-8")
    finally:
        run("zpool", "export", name)
        place.rmdir()
    if mirror:
        mirror.with_suffix(".txt").write_text(text.read_text("utf-8"), "utf-8")


def small(folder):
    image = folder / "small.img"
    btrfs(image, folder / "btrfs.txt", 300, 120, ["-n", "16384"], "noatime", ("zlib", "lzo", "zstd"))
    pack(image, folder / "btrfs.gz")
    kinds = ("zstd", "gzip", "lzjb", "zle", "lz4")
    datasets = [(kind, ["-o", f"compression={kind}"]) for kind in kinds]
    zfs(image, folder / "zfs.txt", 300, 64, ["-O", "compression=off", "-o", "ashift=9"], datasets=datasets)
    pack(image, folder / "zfs.gz")
    image.unlink()
    text = b"".join(b"line %d of a text that compresses %d\n" % (i, i * i % 97) for i in range(3000))
    run_zstd = subprocess.run(["zstd", "-q", "-10", "-c"], input=text, stdout=subprocess.PIPE, check=True)
    (folder / "text.zst").write_bytes(run_zstd.stdout)


GANG = pathlib.Path("/sys/module/zfs/parameters")


def large(folder):
    def each(maker, name, *arguments, **more):
        print("---", name, flush=True)
        maker(folder / f"{name}.img", folder / f"{name}.txt", *arguments, **more)

    both = (8_000, 300)
    each(btrfs, "btrfs-zlib", *both, [], "compress-force=zlib")
    each(btrfs, "btrfs-lzo", *both, ["--csum", "xxhash"], "compress-force=lzo")
    each(btrfs, "btrfs-zstd", *both, ["--csum", "sha256", "-d", "dup"], "compress-force=zstd")
    each(btrfs, "btrfs-none", *both, ["--csum", "blake2", "-n", "4096"], "noatime")
    each(btrfs, "btrfs-mixed", *both, ["-M", "-n", "4096"], "compress=zstd:15")
    each(zfs, "zfs-lz4", *both, ["-O", "compression=lz4"])
    each(zfs, "zfs-zstd", *both, ["-O", "compression=zstd", "-O", "checksum=sha256", "-O", "recordsize=1M",
                                  "-O", "dnodesize=auto", "-O", "xattr=sa"])
    each(zfs, "zfs-gzip", *both, ["-O", "compression=gzip", "-O", "checksum=sha512", "-o", "ashift=12"])
    each(zfs, "zfs-old", *both, ["-o", "version=28", "-O", "version=4", "-O", "checksum=fletcher2",
                                 "-O", "compression=lzjb"])
    each(zfs, "zfs-off", *both, ["-O", "compression=off", "-O", "checksum=blake3", "-o", "ashift=13"])
    each(zfs, "zfs-mirror", *both, ["-O", "compression=zle"], mirror=folder / "zfs-mirror2.img")
    # Nearly everything in pieces.
    settings = {GANG / "metaslab_force_ganging": "3000", GANG / "metaslab_force_ganging_pct": "70"}
    before = {path: path.read_text() for path in settings}
    for path, value in settings.items():
        path.write_text(value)
    try:
        each(zfs, "zfs-gang", 5000, 300, ["-O", "compression=lz4"])
    finally:
        for path, value in before.items():
            path.write_text(value)


def main():
    folder = pathlib.Path(sys.argv[-1])
    folder.mkdir(parents=True, exist_ok=True)
    (large if "--large" in sys.argv else small)(folder)


if __name__ == "__main__":
    main()
