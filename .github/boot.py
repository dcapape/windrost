#!/usr/bin/env python3
"""Starts an ISO of windrost in QEMU and waits for a text on its serial port.

Only for the continuous integration, which has no VirtualBox: the tests are those of `cargo xtask test`.
It fails if the text does not arrive in time, or if the kernel or a program breaks.
"""

import argparse
import pathlib
import socket
import struct
import subprocess
import sys
import time

import usb_devices
import volumes
import where

# What says that something has broken, as in `xtask/src/main.rs`.
BROKEN = ("PÁNICO", "EXCEPCIÓN")
# The only disks that windrost formats are those that start with this. See `xtask/src/disk.rs`.
FORMAT = b"MI-OS: FORMATEAR"
FIRMWARE = "/usr/share/OVMF/OVMF_CODE_4M.fd"
FIRMWARE_VARIABLES = "/usr/share/OVMF/OVMF_VARS_4M.fd"


def make_disk(path, megabytes):
    size = megabytes << 20
    with open(path, "wb") as disk:
        disk.truncate(size)
        disk.write(FORMAT + struct.pack("<I", size // 512))


def make_stick(path):
    """An empty FAT32 volume of 64 MB, without partitions."""
    total, reserved, table = 131072, 32, 1016
    boot = bytearray(512)
    boot[:11] = b"\xEB\x58\x90MSDOS5.0"
    # Sectors of 512 bytes, one in each cluster, and two tables. The root is in the cluster 2.
    boot[11:36] = struct.pack("<HBHBHHBHHHII", 512, 1, reserved, 2, 0, 0, 0xF8, 0, 63, 255, 0, total)
    boot[36:52] = struct.pack("<IHHIHH", table, 0, 0, 2, 1, 6)
    boot[64:90] = struct.pack("<BBBI11s8s", 0x80, 0, 0x29, 0x1234ABCD, b"MEMORIA    ", b"FAT32   ")
    boot[510:] = b"\x55\xAA"
    info = bytearray(512)
    info[:4], info[484:488] = b"RRaA", b"rrAa"
    info[488:496] = b"\xFF" * 8
    info[508:] = b"\x00\x00\x55\xAA"
    label = b"MEMORIA    \x08"
    first = struct.pack("<III", 0x0FFFFFF8, 0x0FFFFFFF, 0x0FFFFFFF)
    with open(path, "wb") as disk:
        disk.truncate(total * 512)
        for at, data in [(0, boot), (1, info), (6, boot), (7, info),
                         (reserved, first), (reserved + table, first), (reserved + 2 * table, label)]:
            disk.seek(at * 512)
            disk.write(data)


def screenshot(monitor, path):
    with socket.socket(socket.AF_UNIX) as qemu:
        qemu.connect(str(monitor))
        qemu.sendall(f"screendump {path} -f png\n".encode())
        time.sleep(2)


def tell(monitor, order):
    with socket.socket(socket.AF_UNIX) as qemu:
        qemu.connect(str(monitor))
        qemu.sendall(f"{order}\n".encode())
        time.sleep(0.5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=pathlib.Path)
    parser.add_argument("expected")
    parser.add_argument("output", type=pathlib.Path, help="folder for the log and the screenshot")
    parser.add_argument("--also", action="append", default=[], metavar="TEXT",
                        help="this has to have come out before too")
    parser.add_argument("--venus", action="store_true",
                        help="with a second graphics card, that draws with the Vulkan of this computer")
    parser.add_argument("--efi", action="store_true")
    parser.add_argument("--disk", type=int, metavar="MB", help="a new disk of that size")
    parser.add_argument("--memory", type=int, default=2048, metavar="MB")
    parser.add_argument("--timeout", type=int, default=240, metavar="SECONDS")
    parser.add_argument("--settle", type=int, default=0, metavar="SECONDS",
                        help="how long it has to keep working after the text")
    parser.add_argument("--enter", metavar="TEXT", help="press Enter when this comes out")
    parser.add_argument("--hubs", action="store_true",
                        help="USB hubs, with a keyboard and a mouse, and what `prueba=concentradores` asks for")
    parser.add_argument("--devices", action="store_true",
                        help="those of `usb_devices.py`, and unplugs the first one when it is asked for")
    parser.add_argument("--peripherals", action="store_true",
                        help="a sound card, and two USB controllers: one with a keyboard, and the other one "
                             "with a mouse and a stick")
    parser.add_argument("--sound", action="store_true", help="a sound card with a microphone, always silent")
    parser.add_argument("--stick", action="store_true",
                        help="a stick in a USB 3 controller, which is unplugged and plugged in when it is asked "
                             "for. After each ejection, `fsck` looks at it")
    parser.add_argument("--edu", action="store_true",
                        help="two devices of PCI for which windrost has no driver")
    parser.add_argument("--camera", action="store_true",
                        help="the camera of `usb_devices.py`, which is unplugged and plugged in when it is asked for")
    parser.add_argument("--card", action="store_true",
                        help="an SD card reader, whose card is taken out and changed when it is asked for")
    parser.add_argument("--usb", action="store_true",
                        help="two USB devices for which windrost has no driver, and unplugs the first one "
                             "and plugs it in again when it is asked for")
    parser.add_argument("--miniport", action="store_true",
                        help="the network card is one for which windrost has no driver, and 10.0.2.100 repeats "
                             "what it is told")
    parser.add_argument("--cards", action="store_true",
                        help="three more network cards, each one with its own network")
    parser.add_argument("--twice", action="store_true",
                        help="restart it after the text, which has to come out again")
    options = parser.parse_args()

    folder = options.output.absolute()
    folder.mkdir(parents=True, exist_ok=True)
    log, monitor = folder / "serial.log", folder / "monitor"
    log.write_bytes(b"")
    fast = pathlib.Path("/dev/kvm").exists()
    command = [
        "qemu-system-x86_64", "-M", "pc", "-smp", "2", "-m", str(options.memory),
        "-accel", "kvm" if fast else "tcg", "-cpu", "host" if fast else "max",
        "-display", "none", "-vga", "std", "-boot", "d",
        "-serial", f"file:{log}",
        "-monitor", f"unix:{monitor},server,nowait",
    ]
    if options.venus:
        # MSI needs the newer machine, whose disks go through AHCI. The screen is still the other card.
        command[command.index("pc")] = "q35"
        command[command.index("none")] = "egl-headless"
        command += [
            "-device", "virtio-gpu-gl-pci,hostmem=1G,blob=true,venus=true",
            "-object", f"memory-backend-memfd,id=memory,size={options.memory}M,share=on",
            "-machine", "memory-backend=memory",
        ]
    if options.miniport:
        command += ["-netdev", "user,id=network,guestfwd=tcp:10.0.2.100:7-cmd:cat",
                    "-device", "rtl8139,netdev=network"]
    else:
        command += ["-netdev", "user,id=network", "-device", "e1000,netdev=network"]
    if options.cards:
        for card in ("e1000e", "igb", "rtl8139"):
            command += ["-netdev", f"user,id={card}", "-device", f"{card},netdev={card}"]
    if not options.twice:
        command.append("-no-reboot")
    if options.efi:
        variables = folder / "variables.fd"
        variables.write_bytes(pathlib.Path(FIRMWARE_VARIABLES).read_bytes())
        command += ["-drive", f"if=pflash,format=raw,readonly=on,file={FIRMWARE}",
                    "-drive", f"if=pflash,format=raw,file={variables}"]
        # The firmware reads a DVD on IDE word by word, and with KVM each one stops the machine: the
        # whole image takes from five minutes to more than ten. On SATA it reads with DMA.
        command += ["-device", "ahci,id=sata", "-device", "ide-cd,bus=sata.0,drive=dvd,bootindex=0",
                    "-drive", f"file={options.iso},format=raw,media=cdrom,readonly=on,if=none,id=dvd"]
    else:
        command += ["-cdrom", str(options.iso)]
    orders = [(options.enter, "sendkey ret")] if options.enter else []
    if options.hubs:
        for device in ("qemu-xhci", "usb-hub,id=hub,port=1", "usb-kbd,port=1.1",
                       "usb-hub,port=1.2", "usb-mouse,port=1.2.1"):
            command += ["-device", device]
        orders += [("Pulsa Intro.", "sendkey ret"), ("Quita el concentrador.", "device_del hub")]
    if options.sound:
        command += ["-audiodev", "none,id=sound", "-device", "intel-hda", "-device", "hda-duplex,audiodev=sound"]
    if options.peripherals:
        make_stick(folder / "stick.img")
        command += ["-audiodev", "none,id=sound", "-device", "intel-hda", "-device", "hda-duplex,audiodev=sound",
                    "-drive", f"file={folder / 'stick.img'},format=raw,if=none,id=stick"]
        for device in ("qemu-xhci,id=one", "usb-kbd,bus=one.0", "qemu-xhci,id=two", "usb-mouse,bus=two.0",
                       "usb-storage,bus=two.0,drive=stick,removable=on,serial=WINDROST1"):
            command += ["-device", device]
    if options.stick:
        stick = folder / "stick.img"
        make_stick(stick)
        plugged = "usb-storage,bus=usb.0,drive=stick,removable=on,id=plugged"
        command += ["-blockdev", f"driver=raw,node-name=stick,file.driver=file,file.filename={stick}",
                    "-device", "qemu-xhci,id=usb", "-device", plugged]
        for turn, system in enumerate(("fat32", "exfat", "ntfs"), 1):
            orders += [(f"saca la memoria {turn}.", "device_del plugged"),
                       (f"pon la memoria {turn}.", lambda system=system: volumes.check(stick, system)),
                       (f"pon la memoria {turn}.", f"device_add {plugged}"),
                       (f"quita la memoria {turn}.", "device_del plugged"),
                       (f"repón la memoria {turn}.", f"device_add {plugged}")]
    if options.edu:
        # `edu` only reaches the first 256 MB if nothing else is said. `igb` has several messages.
        command += ["-device", "edu,dma_mask=0xffffffff", "-device", "igb"]
    if options.card:
        # Their sizes have to be powers of two. The one of 4 GB counts in sectors, and the other one in bytes.
        cards = [folder / "card-1.img", folder / "card-2.img"]
        for card, size in zip(cards, (256 << 20, 4 << 30)):
            make_stick(card)
            with open(card, "r+b") as file:
                file.truncate(size)
        command += ["-device", "sdhci-pci", "-device", "sd-card,drive=card",
                    "-drive", f"file={cards[0]},format=raw,if=none,id=card"]
        orders += [("Saca la tarjeta.", "eject -f card"),
                   ("Pon la otra tarjeta.", f"change card {cards[1]} raw"),
                   ("Saca la otra tarjeta.", "eject -f card")]
    if options.cards:
        orders.append(("Quita el cable.", "set_link network off"))
    if options.miniport:
        orders += [("Desconecta el cable.", "set_link network off"),
                   ("Conecta el cable.", "set_link network on")]
    if options.devices:
        command += usb_devices.arguments(folder, usb_devices.KNOWN)
        orders.append(("Quita el mando.", "device_del pad"))
    if options.usb:
        command += usb_devices.arguments(folder, usb_devices.FOREIGN)
        # Once with each driver.
        for turn in (1, 2, 3):
            orders += [(f"Quita el dispositivo {turn}.", "device_del plain"),
                       (f"Pon el dispositivo {turn}.", usb_devices.plug(folder, "plain", 1, turn))]
    if options.camera:
        command += usb_devices.arguments(folder, usb_devices.CAMERA)
        orders += [("Quita la cámara.", "device_del camera"),
                   ("Pon la cámara.", usb_devices.plug(folder, "camera", 1, 1))]
    if options.disk:
        disk = folder / "disk.img"
        make_disk(disk, options.disk)
        command += ["-drive", f"file={disk},format=raw,if=ide,cache=unsafe"]

    print(f"{options.iso.name}: {'KVM' if fast else 'without KVM'}", flush=True)
    start = time.monotonic()
    found_at = None
    places, broken = "", None
    wanted, restarted = 2 if options.twice else 1, False
    error = f"«{options.expected}» has not come out in {options.timeout} s"
    qemu = subprocess.Popen(command)
    try:
        while time.monotonic() - start < options.timeout + options.settle:
            time.sleep(0.5)
            text = log.read_bytes().decode(errors="replace")
            broken = next((word for word in BROKEN if word in text), None)
            if broken:
                time.sleep(2)  # The rest of the message.
                error = f"windrost has broken: {broken}"
                break
            if qemu.poll() is not None:
                error = "the machine has turned itself off"
                break
            if orders and orders[0][0] in text:
                time.sleep(1)
                order = orders.pop(0)[1]
                if callable(order):
                    order()
                else:
                    tell(monitor, order)
            count = text.count(options.expected)
            if options.twice and count == 1 and not restarted:
                time.sleep(5)  # What it has written has to reach the disk.
                tell(monitor, "system_reset")
                restarted = True
            if found_at is None and count >= wanted:
                found_at = time.monotonic()
            if found_at and time.monotonic() - found_at >= options.settle:
                error = None
                break
            if found_at is None and time.monotonic() - start >= options.timeout:
                break
        if qemu.poll() is None:
            screenshot(monitor, folder / "screen.png")
            if error:
                name = where.namer(options.iso)
                places = where.describe(monitor, name)
                if not broken:
                    # It makes the kernel say what each thread is waiting for.
                    tell(monitor, "nmi")
                    time.sleep(3)
    finally:
        qemu.kill()
        qemu.wait()
        for path in [folder / name for name in ("disk.img", "variables.fd", "monitor")]:
            path.unlink(missing_ok=True)
        for path in folder.glob("usb-*"):
            path.unlink()

    text = log.read_bytes().decode(errors="replace")
    missing = [text for text in options.also if text not in text]
    if missing and not error:
        error = f"it has not come out: {', '.join(missing)}"
    print(where.translate(text, name) if error and places else text)
    if error:
        print(places)
        sys.exit(f"ERROR: {error}")
    print(f"Good, in {time.monotonic() - start:.0f} s")


main()
