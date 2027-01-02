#!/usr/bin/env python3
"""Installs windrost on a disk of QEMU with UEFI, as somebody would do it with the keyboard.

There are two disks, and the one that is not chosen has to stay as it was. The power is cut halfway
through, it is installed again, and then it has to start without the ISO and keep a file.
"""

import argparse
import hashlib
import mmap
import os
import pathlib
import random
import re
import shutil
import socket
import struct
import subprocess
import sys
import time

BROKEN = ("PÁNICO", "EXCEPCIÓN")
FIRMWARE = "/usr/share/OVMF/OVMF_CODE_4M.fd"
FIRMWARE_VARIABLES = "/usr/share/OVMF/OVMF_VARS_4M.fd"
SECTOR = 512
CHOSEN, OTHER = "CHOSEN", "OTHER"
PORTS = {"sata": 46391, "nvme": 46392, "virtio": 46393}
# Writes the file the first time, and shows it the second one.
KEEP = r"run=C:\Windows\System32\cmd.exe /c type C:\kept.txt & echo it-is-still-here>C:\kept.txt"


class Failed(Exception):
    pass


def empty(path, size):
    path.unlink(missing_ok=True)
    path.touch()
    if os.name == "nt":
        subprocess.run(["fsutil", "sparse", "setflag", str(path)], check=True)
    with open(path, "r+b") as disk:
        disk.truncate(size)


def somebodys_disk(path, size):
    """With an old table, a partition that says that it is NTFS, and something in several places."""
    empty(path, size)
    table = bytearray(SECTOR)
    first, sectors = 2048, size // SECTOR - 4096
    table[446:462] = struct.pack("<B3sB3sII", 0, b"\xFF" * 3, 7, b"\xFF" * 3, first, sectors)
    table[510:] = b"\x55\xAA"
    volume = b"\xEB\x52\x90NTFS    " + bytes(499) + b"\x55\xAA"
    noise = random.Random(1)
    with open(path, "r+b") as disk:
        disk.write(table)
        for at in (1 << 20, 600 << 20, size // 2, size - (1 << 20)):
            disk.seek(at)
            disk.write(noise.randbytes(1 << 20))
        disk.seek(first * SECTOR)
        disk.write(volume)


def digest(path):
    """Of what is not zeros, and where it is. The holes are skipped: reading them would take the place of
    the ISO in the memory, and then the firmware takes minutes to read it."""
    size, at, said = path.stat().st_size, 0, hashlib.sha1()
    piece = 1 << 20
    with open(path, "rb", buffering=0) as disk:
        while at < size:
            if hasattr(os, "SEEK_DATA"):
                try:
                    at = os.lseek(disk.fileno(), at, os.SEEK_DATA) // piece * piece
                except OSError:
                    break  # There is nothing else.
            disk.seek(at)
            data = disk.read(piece)
            if data.count(0) != len(data):
                said.update(struct.pack("<Q", at) + data)
            at += piece
    return said.hexdigest()


def read_whole(path):
    """So that it is in the memory."""
    with open(path, "rb", buffering=0) as file:
        while file.read(1 << 24):
            pass


def choose_installer(iso):
    """The entry of the menu that starts on its own is the other one: it is changed in the copy."""
    before, after = b"default_entry: 1\n", b"default_entry: 2\n"
    with open(iso, "r+b") as file, mmap.mmap(file.fileno(), 0) as data:
        at = data.find(before)
        if at < 0 or data.find(before, at + 1) >= 0:
            raise Failed("the menu of the ISO is not as expected")
        data[at:at + len(before)] = after


class Machine:
    def __init__(self, options, name, iso=None, is_real=False):
        folder = options.output
        self.log = folder / f"{name}.log"
        self.log.write_bytes(b"")
        self.screen = folder / f"{name}.png"
        self.start = time.monotonic()
        self.read_from = 0
        self.port = PORTS[options.bus]
        variables = folder / "variables.fd"
        fast = pathlib.Path("/dev/kvm").exists()
        command = [
            options.qemu, "-M", options.machine, "-device", "ahci,id=sata", "-smp", "2", "-m", "4096",
            "-accel", "kvm" if fast else "tcg", "-cpu", ("host" if fast else "max") + (",-hypervisor" if is_real else ""),
            "-display", "none", "-vga", "std", "-nic", "none", "-serial", f"file:{self.log}",
            "-monitor", f"tcp:127.0.0.1:{self.port},server,nowait",
            "-drive", f"if=pflash,format=raw,readonly=on,file={options.firmware}",
        ]
        # Without them, the firmware keeps its variables in memory.
        if options.variables.exists():
            shutil.copyfile(options.variables, variables)
            command += ["-drive", f"if=pflash,format=raw,file={variables}"]
        if options.bus == "virtio":
            command += ["-device", "virtio-scsi-pci,id=scsi"]
        for number, serial in enumerate((OTHER, CHOSEN)):
            path = folder / f"{serial}.img"
            command += ["-drive", f"file={path},format=raw,if=none,id={serial},cache=unsafe"]
            command += ["-device", {
                "sata": f"ide-hd,bus=sata.{number},drive={serial},serial={serial}",
                "nvme": f"nvme,drive={serial},serial={serial}",
                "virtio": f"scsi-hd,bus=scsi.0,scsi-id={number},drive={serial},product={serial}",
            }[options.bus]]
        if iso:
            command += ["-device", "ide-cd,bus=sata.2,drive=dvd,bootindex=0", "-no-reboot",
                        "-drive", f"file={iso},format=raw,media=cdrom,readonly=on,if=none,id=dvd"]
            read_whole(iso)
        self.qemu = subprocess.Popen(command)

    def text(self):
        return self.log.read_bytes().decode(errors="replace").replace("\r", "")

    def tell(self, *orders):
        with socket.create_connection(("127.0.0.1", self.port)) as monitor:
            for order in orders:
                monitor.sendall(f"{order}\n".encode())
                time.sleep(0.2)

    def type(self, text):
        keys = [f"shift-{c.lower()}" if c.isupper() else c for c in text]
        self.tell(*(f"sendkey {key}" for key in keys), "sendkey ret")

    def wait(self, pattern, seconds):
        """Until it comes out after what has already been waited for."""
        limit = time.monotonic() + seconds
        while time.monotonic() < limit:
            text = self.text()
            broken = next((word for word in BROKEN if word in text), None)
            if broken:
                time.sleep(2)
                raise Failed(f"windrost has broken: {broken}")
            if found := re.compile(pattern).search(text, self.read_from):
                self.read_from = found.end()
                return found
            if self.qemu.poll() is not None:
                raise Failed(f"the machine has turned itself off: {self.qemu.returncode}")
            time.sleep(0.05)
        raise Failed(f"«{pattern}» has not come out in {seconds} s")

    def describe(self):
        """What the machine and its threads are doing, for when it stops answering."""
        try:
            with socket.create_connection(("127.0.0.1", self.port), timeout=10) as monitor:
                monitor.sendall(b"info registers -a\ninfo blockstats\n")
                time.sleep(3)
                print(monitor.recv(1 << 16).decode(errors="replace"))
        except OSError as error:
            print(f"The monitor does not answer: {error}")
        for thread in pathlib.Path(f"/proc/{self.qemu.pid}/task").iterdir():
            said = [(thread / name).read_text().strip() for name in ("comm", "wchan", "stat")]
            print(*said)
        subprocess.run(["free", "-m"])

    def __enter__(self):
        return self

    def __exit__(self, kind, error, trace):
        if self.qemu.poll() is None:
            if kind and pathlib.Path("/proc").exists():
                self.describe()
            try:
                self.tell(f"screendump {self.screen.as_posix()} -f png")
                time.sleep(1)
            except OSError:
                pass
            self.qemu.kill()
        self.qemu.wait()
        if kind:
            print(self.text()[-6000:])
        print(f"  {self.log.stem}: {time.monotonic() - self.start:.0f} s", flush=True)


def open_list(machine, options):
    """Returns the number of the disk to choose, and what is said of it."""
    machine.wait("2  English", options.timeout)
    machine.type("1")
    machine.wait("--- Instalar windrost en un disco ---", 60)
    entries = machine.wait(r"(?s)\n(  1  .*)Número del disco", 60)[1]
    found = re.findall(r"(?ms)^  (\d)  (.*?)\n\n", entries + "\n\n")
    if len(found) != 2:
        raise Failed("there should be two disks")
    return next(one for one in found if CHOSEN in one[1])


def start_installing(machine, number):
    machine.type(number)
    machine.wait("Se pierde para siempre", 30)
    machine.wait("Escribe BORRAR", 30)


def install(options, iso):
    chosen = options.output / f"{CHOSEN}.img"
    before = digest(chosen)
    # What does not say that it is a virtual machine counts as a real computer: there it refuses.
    with Machine(options, "0-real", iso, is_real=True) as machine:
        number, entry = open_list(machine, options)
        if "No se instala" not in entry:
            raise Failed("it does not refuse in the list")
        machine.type(number)
        machine.wait("No se instala", 30)
        machine.wait("Pulsa Intro para seguir", 30)
        machine.type("")
        machine.wait("Número del disco", 30)
        if "BORRAR" in machine.text():
            raise Failed("it offers to erase the disk of a real computer")
    if digest(chosen) != before:
        raise Failed("it has written on a real computer")
    with Machine(options, "1-cut", iso) as machine:
        number, entry = open_list(machine, options)
        if "Parece vacío" not in entry:
            raise Failed("the disk should look empty")
        start_installing(machine, number)
        # Neither another word nor the same one in lower case.
        machine.type("borrar")
        machine.wait("No se ha escrito nada en el disco", 30)
        if digest(chosen) != before:
            raise Failed("it has written without the word")
        machine.wait("Número del disco", 60)
        start_installing(machine, number)
        machine.type("BORRAR")
        machine.wait("  10 %", options.timeout)
        machine.qemu.kill()
    with Machine(options, "2-install", iso) as machine:
        number, entry = open_list(machine, options)
        if "sin terminar" not in entry:
            raise Failed("the disk should have an unfinished installation")
        start_installing(machine, number)
        machine.type("BORRAR")
        machine.wait(r"\[ok\] windrost está instalado", options.timeout)
        machine.wait("pulsa Intro", 30)
        machine.type("")
        # It restarts, which here turns it off.
        machine.qemu.wait(60)


def set_command_line(disk, extra):
    """Adds something to the command line of the installed kernel: in the first sector of that file, and
    in its size in the folder."""
    with open(disk, "r+b") as file, mmap.mmap(file.fileno(), 1 << 29) as data:
        start = 2048 * SECTOR
        per_cluster, reserved, tables = struct.unpack_from("<BHB", data, start + 13)
        table, = struct.unpack_from("<I", data, start + 36)
        entry = data.find(b"LIMINE~1CON", start)
        if entry < 0:
            raise Failed("limine.conf is not there")
        high, = struct.unpack_from("<H", data, entry + 20)
        low, size = struct.unpack_from("<HI", data, entry + 26)
        cluster = (high << 16 | low) - 2
        at = start + (reserved + tables * table + cluster * per_cluster) * SECTOR
        old = data[at:at + size]
        new = old.rstrip(b"\n") + b" " + extra.encode() + b"\n"
        if not old.startswith(b"timeout: 0\n") or len(new) > SECTOR:
            raise Failed(f"limine.conf is not as expected: {old}")
        data[at:at + len(new)] = new
        data[entry + 28:entry + 32] = struct.pack("<I", len(new))


def check_with_others(options):
    """What other programs say of the disk."""
    disk = options.output / f"{CHOSEN}.img"
    if not shutil.which("sgdisk"):
        print("  without sgdisk, the disk is not checked with other programs")
        return
    said = subprocess.run(["sgdisk", "-v", "-p", disk], capture_output=True, text=True).stdout
    print(said)
    if "No problems found" not in said:
        raise Failed("sgdisk finds problems")
    places = re.findall(r"(?m)^ +(\d) +(\d+) +(\d+) ", said)
    if len(places) != 2:
        raise Failed("there should be two partitions")
    for (number, first, last), check in zip(places, (["fsck.vfat", "-n"], ["ntfsfix", "-n"])):
        part = options.output / f"partition{number}.img"
        subprocess.run(["dd", f"if={disk}", f"of={part}", "bs=1M", "conv=sparse", "status=none",
                        "iflag=skip_bytes,count_bytes", f"skip={int(first) * SECTOR}",
                        f"count={(int(last) - int(first) + 1) * SECTOR}"], check=True)
        result = subprocess.run([*check, part])
        part.unlink()
        if result.returncode:
            raise Failed(f"{check[0]} finds problems")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=pathlib.Path, help="windrost-livecd.iso")
    parser.add_argument("output", type=pathlib.Path, help="folder for the logs and the screenshots")
    parser.add_argument("--bus", choices=("sata", "nvme", "virtio"), default="sata")
    parser.add_argument("--size", type=int, default=8, metavar="GB")
    parser.add_argument("--timeout", type=int, default=600, metavar="SECONDS")
    parser.add_argument("--machine", default="pc")
    parser.add_argument("--keep", action="store_true", help="leave the disks there")
    parser.add_argument("--qemu", default="qemu-system-x86_64")
    parser.add_argument("--firmware", type=pathlib.Path, default=FIRMWARE)
    parser.add_argument("--variables", type=pathlib.Path, default=pathlib.Path(FIRMWARE_VARIABLES))
    options = parser.parse_args()
    options.output = options.output.absolute()
    options.output.mkdir(parents=True, exist_ok=True)
    other, chosen = (options.output / f"{name}.img" for name in (OTHER, CHOSEN))
    iso = options.output / "installer.iso"
    try:
        somebodys_disk(other, options.size << 30)
        empty(chosen, options.size << 30)
        before = digest(other)
        shutil.copyfile(options.iso, iso)
        choose_installer(iso)

        install(options, iso)
        iso.unlink()
        check_with_others(options)
        # As it has been left, without the ISO.
        with Machine(options, "3-desktop") as machine:
            machine.wait("rust-shell.exe", options.timeout)
            time.sleep(30)
            machine.wait("", 1)
        set_command_line(chosen, KEEP)
        with Machine(options, "4-file") as machine:
            machine.wait(r"\[ok\] programas completados", options.timeout)
            # The kernel shows the whole command line: what the file has is a line of its own.
            if re.search("(?m)^it-is-still-here *$", machine.text()):
                raise Failed("the file was already there")
            time.sleep(5)
            machine.tell("system_reset")
            machine.wait("(?m)^it-is-still-here *$", options.timeout)
            machine.wait(r"\[ok\] programas completados", options.timeout)
        if digest(other) != before:
            raise Failed("the disk that was not chosen has changed")
        print("Good: installed, and the other disk is identical")
    except (Failed, subprocess.TimeoutExpired) as error:
        sys.exit(f"ERROR: {error}")
    finally:
        iso.unlink(missing_ok=True)
        if not options.keep:
            for path in (other, chosen, options.output / "variables.fd"):
                path.unlink(missing_ok=True)


main()
