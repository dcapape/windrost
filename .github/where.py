"""Where each processor is when windrost does not answer: its registers and what its stack has of the
kernel, with the names that the kernel of the ISO itself has."""

import bisect
import re
import socket
import struct
import time

# How much of each stack is looked at, in numbers of eight bytes.
DEPTH = 400


def ask(monitor, order):
    """What the monitor of QEMU answers."""
    with socket.socket(socket.AF_UNIX) as qemu:
        qemu.connect(str(monitor))
        qemu.settimeout(1)
        qemu.sendall(f"{order}\n".encode())
        text = b""
        try:
            while part := qemu.recv(1 << 16):
                text += part
        except TimeoutError:
            pass
    return text.decode(errors="replace")


def symbols(iso):
    """The functions of the kernel: where they start, where they end and what they are called."""
    data = iso.read_bytes()
    at = -1
    while (at := data.find(b"\x7fELF\x02\x01", at + 1)) >= 0:
        sections, = struct.unpack_from("<Q", data, at + 0x28)
        size, count = struct.unpack_from("<HH", data, at + 0x3A)
        if size != 64 or at + sections + size * count > len(data):
            continue
        table = [struct.unpack_from("<IIQQQQIIQQ", data, at + sections + 64 * n) for n in range(count)]
        found = []
        for _, kind, _, _, place, length, link, *_ in table:
            if kind != 2:
                continue
            names = at + table[link][4]
            for name, about, _, _, start, extent in struct.iter_unpack(
                    "<IBBHQQ", data[at + place:at + place + length]):
                if about & 15 == 2 and extent:
                    end = data.index(b"\0", names + name)
                    found.append((start, start + extent, data[names + name:end].decode()))
        if found:
            return sorted(found)
    return []


def namer(iso):
    """What says in which function an address is, or `None`."""
    functions = symbols(iso)
    starts = [start for start, *_ in functions]

    def name(address):
        at = bisect.bisect_right(starts, address) - 1
        if at < 0 or address >= functions[at][1]:
            return None
        return f"{functions[at][2]}+{address - starts[at]:#x}"

    return name


def translate(text, name):
    """The same text, with a line for each address of the kernel that is known."""
    def put(found):
        called = name(int(found[0], 16))
        return f"\n   {called}" if called else found[0]
    return re.sub(r"0xffffffff[0-9a-f]{8}\b", put, text)


def describe(monitor, name):
    """A text with all of it."""
    lines = []
    count = len(re.findall(r"CPU #", ask(monitor, "info cpus")))
    # Twice, in case it goes round.
    for _ in range(2):
        for cpu in range(count):
            # Each connection starts with the first one.
            registers = ask(monitor, f"cpu {cpu}\ninfo registers")
            value = dict(re.findall(r"\b(R[A-Z0-9]{2}|CR\d|RFL)\s*=\s*([0-9a-f]+)", registers))
            rip, rsp = (int(value.get(one, "0"), 16) for one in ("RIP", "RSP"))
            lines.append(f"== processor {cpu}: {name(rip) or hex(rip)}, "
                         + ", ".join(f"{one}={value.get(one)}" for one in ("RSP", "RFL", "CR2", "CR3")))
            apic = ask(monitor, f"cpu {cpu}\ninfo lapic")
            lines += [line.strip() for line in apic.splitlines() if re.search(r"TPR|PPR|ISR|IRR", line)]
            stack = ask(monitor, f"cpu {cpu}\nx /{DEPTH}gx {rsp:#x}")
            for number in re.findall(r"0x[0-9a-f]{16}\b", stack):
                if called := name(int(number, 16)):
                    lines.append(f"   {called}")
        time.sleep(1)
    lines += [line for line in ask(monitor, "info pic").splitlines() if line.startswith("pic")]
    return "\n".join(lines)
