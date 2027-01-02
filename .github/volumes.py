#!/usr/bin/env python3
"""Looks at what windrost writes on the volumes of USB sticks with the tools of Linux.

    volumes.py CORTES FOLDER

`cortes` is the simulator of power cuts, which has the same code as the kernel. In each format:

- A volume that it formats and fills has to pass `fsck`, and Linux has to read the same in it.
- One that Linux makes and fills has to go on passing it after `cortes` has changed it.
"""

import pathlib
import subprocess
import sys

MEGABYTES = 200
CHECKS = {
    "fat32": ["fsck.fat", "-n", "-v"],
    "exfat": ["fsck.exfat", "-n"],
    "ntfs": ["ntfsfix", "-n"],
}
MAKERS = {
    "fat32": ["mkfs.fat", "-F", "32"],
    "exfat": ["mkfs.exfat"],
    "ntfs": ["mkfs.ntfs", "-F", "-Q"],
}
KINDS = {"fat32": "vfat", "exfat": "exfat", "ntfs": "ntfs-3g"}


def check(image, system):
    """Fails if `fsck` finds anything."""
    result = subprocess.run([*CHECKS[system], str(image)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    print(f"--- {' '.join(CHECKS[system])} {image.name}: {result.returncode}")
    print(result.stdout.decode(errors="replace"), flush=True)
    if result.returncode:
        raise RuntimeError(f"{image.name} is not right")


class Mounted:
    def __init__(self, image, system, can_write=False):
        self.image, self.system, self.can_write = image, system, can_write
        self.place = image.with_suffix(".mounted")

    def __enter__(self):
        self.place.mkdir(exist_ok=True)
        options = f"loop,{'rw' if self.can_write else 'ro'},uid={subprocess.check_output(['id', '-u'], text=True).strip()}"
        if self.system != "ntfs":
            options += ",iocharset=utf8"
        subprocess.run(["sudo", "mount", "-t", KINDS[self.system], "-o", options, self.image, self.place],
                       check=True)
        return self.place

    def __exit__(self, *_):
        subprocess.run(["sudo", "umount", self.place], check=True)
        self.place.rmdir()


def digest(data):
    """FNV-1a, as `cortes` has it."""
    value = 0xCBF29CE484222325
    for byte in data:
        value = (value ^ byte) * 0x100000001B3 & 0xFFFFFFFFFFFFFFFF
    return value


def listing(text):
    """What `cortes` says that there is, without the files of NTFS itself."""
    lines = [line.split(" ", 2) for line in text.splitlines()]
    return {path: (sum, int(size)) for sum, size, path in lines if not path.startswith("\\$")}


def compare(image, system, expected):
    with Mounted(image, system) as place:
        found = {}
        for path in place.rglob("*"):
            if path.is_file():
                data = path.read_bytes()
                name = "\\" + str(path.relative_to(place)).replace("/", "\\")
                found[name] = (f"{digest(data):016x}", len(data))
    if found != expected:
        different = [name for name in {*found, *expected} if found.get(name) != expected.get(name)]
        raise RuntimeError(f"Linux does not see the same in {image.name}: {sorted(different)[:10]}")
    print(f"{image.name}: {len(found)} files, the same", flush=True)


def fill(place):
    folder = place / "Carpeta ñ"
    folder.mkdir()
    for number in range(300):
        name = f"{'archivo' * (1 + number % 9)} {number} €.txt"
        (folder if number % 3 else place).joinpath(name).write_bytes(bytes([number % 251]) * (number * 91 % 20000))
    for number in range(0, 300, 7):
        name = f"{'archivo' * (1 + number % 9)} {number} €.txt"
        (folder if number % 3 else place).joinpath(name).unlink()
    (place / "big.bin").write_bytes(bytes(range(256)) * 8000)


def main():
    cortes, folder = pathlib.Path(sys.argv[1]).absolute(), pathlib.Path(sys.argv[2]).absolute()
    folder.mkdir(parents=True, exist_ok=True)
    subprocess.run([cortes, "--save-sticks", folder], check=True)
    for system in CHECKS:
        image = folder / f"{system}.img"
        check(image, system)
        compare(image, system, listing((folder / f"{system}.img.txt").read_text("utf-8")))

        image, changed = folder / f"linux-{system}.img", folder / f"changed-{system}.img"
        with open(image, "wb") as file:
            file.truncate(MEGABYTES << 20)
        subprocess.run([*MAKERS[system], image], check=True)
        with Mounted(image, system, True) as place:
            fill(place)
        check(image, system)
        result = subprocess.run([cortes, "--read", image, changed], stdout=subprocess.PIPE, check=True)
        check(changed, system)
        compare(changed, system, listing(result.stdout.decode()))
    print("Good")


if __name__ == "__main__":
    main()
