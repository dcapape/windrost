"""USB devices that do not exist, for `boot.py --devices`: QEMU has none that programs use on their own.

Each one is behind a socket that QEMU opens with `usb-redir`, and speaks the usbredir protocol
(https://gitlab.freedesktop.org/spice/usbredir). They are numbered as pid.codes does for tests.

- A gamepad: what it is told with the output report 2 comes back in the input report 1, and it keeps what
  it gets with the feature report 3.
- One for WinUSB, which says so with the first version of Microsoft's descriptors: what goes to its
  endpoint 2 comes back from 1.
- One with two interfaces: one like the previous one, which says it with the second version, and a HID one
  with two collections.

For `--usb`, two that nobody knows how to use, which need a driver of Windows:

- One that is as the one for WinUSB, but that does not say it.
- One with a HID interface, which windrost uses, and another one like the previous one.

For `--camera`, a camera.
"""

import collections
import pathlib
import socket
import struct
import threading
import time

VENDOR = 0x1209
CONTROL, BULK, INTERRUPT, NONE = 0, 2, 3, 255
SUCCESS, CANCELLED, STALL = 0, 1, 4

PAD_REPORTS = bytes.fromhex(
    "05010905a1018501050919012910150025017501951081020501093925077504"
    "950181428103a1000930093109320935 26ff00750895048102c085020600ff09"
    "019503910285030902950 8b102c0".replace(" ", ""))
# Volume keys, and eight bytes of its own.
KEYS_REPORTS = bytes.fromhex(
    "050c0901a101850115002501 09e909ea75019502810295068103c0"
    "0600ff0901a1018502 1500 26ff00 0902 7508 9508 8102 0903 9508 9102 c0".replace(" ", ""))


def wide(text):
    return (text + "\0").encode("utf-16-le")


def text_descriptor(text):
    data = text.encode("utf-16-le")
    return bytes([len(data) + 2, 3]) + data


def interface(number, kind, endpoints, reports=None):
    data = bytes([9, 4, number, 0, len(endpoints), *kind, 0])
    if reports:
        data += struct.pack("<BBHBBBH", 9, 0x21, 0x111, 0, 1, 0x22, len(reports))
    for address, attributes, packet, interval in endpoints:
        data += struct.pack("<BBBBHB", 7, 5, address, attributes, packet, interval)
    return data


class Device:
    product = 0
    speed = 1
    version = 0x200
    name = ""
    serial = None
    interfaces = []  # Number, class, endpoints and reports.

    def __init__(self, path):
        self.kept = bytes(8)
        self.vendor_data = b""
        self.reads = collections.defaultdict(collections.deque)
        self.data = collections.defaultdict(collections.deque)
        # The endpoints that are being listened to, and what the others have to say.
        self.heard = set()
        self.held = collections.defaultdict(list)
        self.next = 0
        self.is_wide = False
        self.lock = threading.Lock()
        path = pathlib.Path(path)
        path.unlink(missing_ok=True)
        self.server = socket.socket(socket.AF_UNIX)
        self.server.bind(str(path))
        self.server.listen(1)
        threading.Thread(target=self.run, daemon=True).start()

    # --- The protocol ---

    def send(self, kind, number, body):
        head = struct.pack("<IIQ" if self.is_wide else "<III", kind, len(body), number)
        self.connection.sendall(head + body)

    def take(self, size):
        data = b""
        while len(data) < size:
            piece = self.connection.recv(size - len(data))
            if not piece:
                raise EOFError
            data += piece
        return data

    def run(self):
        # Each time that it is plugged in, QEMU opens another one.
        while True:
            self.connection, _ = self.server.accept()
            self.is_wide = False
            for one in (self.reads, self.data, self.held, self.heard):
                one.clear()
            self.start_again()
            self.serve()

    def start_again(self):
        """What changes while it is plugged in is left as at first."""

    def serve(self):
        # Its version, how big the packets of the endpoints are, and numbers and sizes with all their bits.
        abilities = 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6
        try:
            self.send(0, 0, b"windrost".ljust(64, b"\0") + struct.pack("<I", abilities))
            _, size, _ = struct.unpack("<III", self.take(12))
            self.take(size)
            self.is_wide = True
            self.introduce()
            while True:
                kind, size, number = struct.unpack("<IIQ", self.take(16))
                self.attend(kind, number, self.take(size))
        except (EOFError, OSError):
            pass

    def introduce(self):
        self.introduce_points()
        self.send(1, 0, struct.pack("<BBBBHHH", self.speed, 0, 0, 0, VENDOR, self.product, 0x102))

    def introduce_points(self):
        kinds, intervals, owners, packets = [NONE] * 32, [0] * 32, [0] * 32, [0] * 32
        kinds[0] = kinds[16] = CONTROL
        packets[0] = packets[16] = 64
        for number, _, endpoints, _ in self.interfaces:
            for address, attributes, packet, interval in endpoints:
                at = (address & 0x80) >> 3 | address & 0xF
                kinds[at], intervals[at], owners[at], packets[at] = attributes, interval, number, packet
        self.send(5, 0, bytes(kinds + intervals + owners) + struct.pack("<32H", *packets))
        numbers = [one[0] for one in self.interfaces]
        classes = [[one[1][at] for one in self.interfaces] for at in range(3)]
        columns = [bytes(column).ljust(32, b"\0") for column in [numbers, *classes]]
        self.send(4, 0, struct.pack("<I", len(numbers)) + b"".join(columns))

    def attend(self, kind, number, body):
        if kind == 6:
            self.send(8, number, bytes([SUCCESS, body[0]]))
        elif kind == 7:
            self.send(8, number, bytes([SUCCESS, 1]))
        elif kind == 9:
            self.send(11, number, bytes([SUCCESS, body[0], body[1]]))
        elif kind == 10:
            self.send(11, number, bytes([SUCCESS, body[0], 0]))
        elif kind in (15, 16):
            self.send(17, number, bytes([SUCCESS, body[0]]))
            (self.heard.add if kind == 15 else self.heard.discard)(body[0])
            if kind == 15:
                for data in self.held.pop(body[0], []):
                    self.report(body[0], data)
        elif kind == 21:
            for address, reads in self.reads.items():
                for one in [one for one in reads if one[0] == number]:
                    reads.remove(one)
                    self.answer_bulk(number, address, CANCELLED, b"")
        elif kind == 100:
            endpoint, request, to, _, value, index, length = struct.unpack("<BBBBHHH", body[:10])
            answer = self.control(to, request, value, index, body[10:])
            status = STALL if answer is None else SUCCESS
            answer = (answer or b"")[:length]
            count = len(answer) if to & 0x80 else length
            head = struct.pack("<BBBBHHH", endpoint, request, to, status, value, index, count)
            self.send(100, number, head + (answer if to & 0x80 else b""))
        elif kind == 101:
            endpoint, _, low, _, high = struct.unpack("<BBHIH", body[:10])
            size = low | high << 16
            if endpoint & 0x80:
                self.reads[endpoint].append((number, size))
            else:
                self.answer_bulk(number, endpoint, SUCCESS, b"", size)
                self.data[0x80 | endpoint - 1].append(body[10:])
            self.give()
        elif kind == 103:
            endpoint, _, length = struct.unpack("<BBH", body[:4])
            self.send(103, number, struct.pack("<BBH", endpoint, SUCCESS, length))
            self.told(body[4:])

    def answer_bulk(self, number, endpoint, status, data, size=None):
        size = len(data) if size is None else size
        head = struct.pack("<BBHIH", endpoint, status, size & 0xFFFF, 0, size >> 16)
        self.send(101, number, head + data)

    def give(self):
        for endpoint, reads in self.reads.items():
            data = self.data[endpoint]
            while reads and data:
                number, size = reads.popleft()
                one = data.popleft()
                if len(one) > size:
                    data.appendleft(one[size:])
                self.answer_bulk(number, endpoint, SUCCESS, one[:size])

    def report(self, endpoint, data):
        # QEMU throws away what it gets before it listens; a real device keeps it until it is asked.
        if endpoint not in self.heard:
            print(f"{self.name}: a report waits until it is listened to", flush=True)
            self.held[endpoint].append(data)
            return
        self.next += 1
        self.send(103, self.next, struct.pack("<BBH", endpoint, SUCCESS, len(data)) + data)

    # --- What it is ---

    def descriptor(self):
        serial = 3 if self.serial else 0
        return struct.pack("<BBHBBBBHHHBBBB", 18, 1, self.version, 0, 0, 0, 64, VENDOR, self.product,
                           0x102, 1, 2, serial, 1)

    def configuration(self):
        data = b"".join(interface(*one) for one in self.interfaces)
        return struct.pack("<BBHBBBBB", 9, 2, 9 + len(data), len(self.interfaces), 1, 0, 0x80, 50) + data

    def control(self, to, request, value, index, data):
        kind, at = value >> 8, value & 0xFF
        if (to, request) == (0x80, 6):
            if kind == 1:
                return self.descriptor()
            if kind == 2:
                return self.configuration()
            if kind == 3:
                texts = {1: "windrost", 2: self.name, 3: self.serial, 7: "siete"}
                if at == 0:
                    return b"\x04\x03\x09\x04"
                return text_descriptor(texts[at]) if texts.get(at) else self.windows_text(at)
            if kind == 15:
                return self.abilities()
            return None
        if (to, request) == (0x81, 6) and kind == 0x22:
            return next((one[3] for one in self.interfaces if one[0] == index), None)
        if to & 0x60 == 0x40:
            return self.vendor(to, request, value, index, data)
        if to & 0x60 == 0x20:
            if request == 1:
                return self.asked(kind, at)
            if request == 9:
                return self.set(kind, at, data)
            return b""
        # Status, and clearing the halt of an endpoint.
        return bytes(2) if to & 0x80 else b""

    def windows_text(self, at):
        return None

    def abilities(self):
        return None

    def told(self, data):
        pass

    def asked(self, kind, number):
        return None

    def set(self, kind, number, data):
        return None

    def vendor(self, to, request, value, index, data):
        """Two of its own: 0x42 keeps something and 0x43 gives it back. The others are refused."""
        if request == 0x42:
            self.vendor_data = data
            return b""
        if request == 0x43:
            return self.vendor_data + struct.pack("<HH", value, index)
        return None


class Pad(Device):
    product = 1
    name = "Mando de pruebas"
    serial = "PAD 1"
    interfaces = [(0, (3, 0, 0), [(0x81, INTERRUPT, 64, 4), (0x01, INTERRUPT, 64, 4)], PAD_REPORTS)]
    state = bytes([1, 0, 0, 8, 128, 128, 128, 128])

    def told(self, data):
        a, b, c = data[1:4]
        self.state = bytes([1, a, b, c & 0xF, a, b, c, 0xFF])
        self.report(0x81, self.state)

    def asked(self, kind, number):
        return {(1, 1): self.state, (3, 3): b"\x03" + self.kept}.get((kind, number))

    def set(self, kind, number, data):
        if (kind, number) == (2, 2):
            self.told(data)
            return b""
        if (kind, number) == (3, 3):
            self.kept = data[1:]
            return b""
        return None


LOOP = [(0x81, BULK, 512, 0), (0x02, BULK, 512, 0)]


class Loop(Device):
    product = 2
    speed = 2
    name = "Eco de pruebas"
    interfaces = [(0, (0xFF, 0, 0), LOOP, None)]
    guid = "{6d1f1c0e-52a7-4f0f-9f4e-0a4b1c2d3e4f}"
    code = 0x21

    def windows_text(self, at):
        return text_descriptor("MSFT100") + bytes([self.code, 0]) if at == 0xEE else None

    def control(self, to, request, value, index, data):
        answer = super().control(to, request, value, index, data)
        # Its size counts those two bytes too.
        if answer and value == 0x3EE and (to, request) == (0x80, 6):
            answer = bytes([18]) + answer[1:]
        return answer

    def vendor(self, to, request, value, index, data):
        if request != self.code:
            return super().vendor(to, request, value, index, data)
        if index == 4:
            return struct.pack("<IHHB7x", 40, 0x100, 4, 1) + struct.pack("<BB8s8s6x", 0, 1, b"WINUSB", b"")
        if index == 5:
            name, guid = wide("DeviceInterfaceGUID"), wide(self.guid)
            one = struct.pack("<IIH", 14 + len(name) + len(guid), 1, len(name)) + name
            one += struct.pack("<I", len(guid)) + guid
            return struct.pack("<IHHH", 10 + len(one), 0x100, 5, 1) + one
        return None


class Both(Device):
    product = 3
    speed = 2
    version = 0x210
    name = "Varios de pruebas"
    serial = "VARIOS"
    interfaces = [(0, (0xFF, 0, 0), LOOP, None),
                  (1, (3, 0, 0), [(0x83, INTERRUPT, 64, 4), (0x03, INTERRUPT, 64, 4)], KEYS_REPORTS)]
    guid = "{0f7a6c52-93d1-4b6e-8a55-7c1d2e3f4a5b}"
    code = 0x31

    def windows_set(self):
        name, guid = wide("DeviceInterfaceGUIDs"), wide(self.guid) + b"\0\0"
        one = struct.pack("<HH8s8s", 20, 3, b"WINUSB", b"")
        one += struct.pack("<HHHH", 10 + len(name) + len(guid), 4, 7, len(name)) + name
        one += struct.pack("<H", len(guid)) + guid
        part = struct.pack("<HHBBH", 8, 2, 0, 0, 8 + len(one)) + one
        middle = struct.pack("<HHBBH", 8, 1, 0, 0, 8 + len(part)) + part
        return struct.pack("<HHIH", 10, 0, 0x06030000, 10 + len(middle)) + middle

    def abilities(self):
        platform = bytes.fromhex("df60ddd88945c74c9cd2659d9e648a9f")
        one = struct.pack("<BBBB16sIHBB", 28, 16, 5, 0, platform, 0x06030000, len(self.windows_set()),
                          self.code, 0)
        return struct.pack("<BBHB", 5, 15, 5 + len(one), 1) + one

    def vendor(self, to, request, value, index, data):
        if (request, index) == (self.code, 7):
            return self.windows_set()
        return super().vendor(to, request, value, index, data)

    def told(self, data):
        # What the second collection is told comes back, and the volume goes up.
        self.report(0x83, b"\x02" + data[1:])
        self.report(0x83, b"\x01\x01")


class Plain(Device):
    product = 4
    speed = 2
    name = "Dispositivo sin controlador"
    serial = "SIN 1"
    interfaces = [(0, (0xFF, 0, 0), LOOP, None)]


class Mixed(Device):
    product = 5
    speed = 2
    name = "Mezcla de pruebas"
    serial = "MEZCLA"
    interfaces = [(0, (3, 0, 0), [(0x83, INTERRUPT, 64, 4), (0x03, INTERRUPT, 64, 4)], KEYS_REPORTS),
                  (1, (0xFF, 0, 0), LOOP, None)]


# Of 64x48, with its left half red and the right one blue, without the tables that are always the same: many
# cameras leave them out.
HALVES = bytes.fromhex(
    "ffd8ffdb0043000302020302020303030304030304050805050404050a070706080c0a0c0c0b0a0b0b0d0e12100d0e110e0b"
    "0b1016101113141515150c0f171816141812141514ffdb00430103040405040509050509140d0b0d14141414141414141414"
    "14141414141414141414141414141414141414141414141414141414141414141414141414141414ffc00011080030004003"
    "012200021101031101ffda000c03010002110311003f00f9d28a28afc30ff54c28a28a00f02a28a2bfdc63fc740a28a2803d"
    "f68a28aff0e4ff0062c28a28a00f02a28a2bfdc63fc740a28a2803df68a28aff000e4ff62c28a28a00f02a28a2bfdc63fc74"
    "0a28a2803fffd9")


class Camera(Device):
    """It sends images without stopping, without compressing (160x120, 30 in each second) or as JPEG (64x48).
    In the first ones, the brightness of each point is its column, plus its row, plus the number of the image."""
    product = 6
    speed = 2
    name = "Cámara de pruebas"
    serial = "CAMARA"
    WIDTH, HEIGHT, INTERVAL = 160, 120, 333333
    # The way of the interface of the images, and what fits in each packet. There is one in each millisecond.
    WAYS = {1: 512, 2: 3072}

    def __init__(self, path):
        self.way = 0
        self.agreed = bytes(34)
        self.is_sending = False
        super().__init__(path)

    def start_again(self):
        self.way = 0
        self.is_sending = False

    def interfaces_now(self):
        points = [] if self.way == 0 else [(0x81, 1, self.WAYS[self.way], 4)]
        return [(0, (0x0E, 1, 0), [], None), (1, (0x0E, 2, 0), points, None)]

    def introduce_points(self):
        self.interfaces = self.interfaces_now()
        super().introduce_points()

    def configuration(self):
        def of_class(*parts):
            body = b"".join(parts)
            return bytes([len(body) + 2, 0x24]) + body

        def frame(kind, width, height):
            size = width * height * 2
            return of_class(struct.pack("<BBBHHIIIIBI", kind, 1, 0, width, height, size * 240, size * 240,
                                        size, self.INTERVAL, 1, self.INTERVAL))

        yuy2 = b"YUY2" + bytes.fromhex("00001000800000aa00389b71")
        control = of_class(struct.pack("<BHHIBB", 1, 0x110, 13, 48000000, 1, 1))
        formats = (of_class(struct.pack("<BBB16sBBBBBB", 4, 1, 1, yuy2, 16, 1, 0, 0, 0, 0))
                   + frame(5, self.WIDTH, self.HEIGHT)
                   + of_class(struct.pack("<BBBBBBBBB", 6, 2, 1, 1, 1, 0, 0, 0, 0))
                   + frame(7, 64, 48))
        header = of_class(struct.pack("<BBHBBBBBBBB", 1, 2, 15 + len(formats), 0x81, 0, 2, 0, 0, 0, 1, 0), b"\0")
        data = bytes([8, 11, 0, 2, 0x0E, 3, 0, 0])
        data += interface(0, (0x0E, 1, 0), []) + control
        data += interface(1, (0x0E, 2, 0), []) + header + formats
        for way, packet in self.WAYS.items():
            # Those of more than 1024 go in several pieces.
            pieces = -(-packet // 1024)
            packet = packet // pieces | (pieces - 1) << 11
            data += bytes([9, 4, 1, way, 1, 0x0E, 2, 0, 0]) + struct.pack("<BBBBHB", 7, 5, 0x81, 5, packet, 4)
        return struct.pack("<BBHBBBBB", 9, 2, 9 + len(data), 2, 1, 0, 0x80, 250) + data

    def descriptor(self):
        # It has an association.
        data = bytearray(super().descriptor())
        data[4:7] = bytes([0xEF, 2, 1])
        return bytes(data)

    def asked(self, kind, number):
        return self.agreed if kind in (1, 2) else None

    def control(self, to, request, value, index, data):
        if (to, request) == (0x21, 1) and value >> 8 in (1, 2):
            one, frames = data[2], data[3]
            if one not in (1, 2) or frames != 1:
                return None
            size = self.WIDTH * self.HEIGHT * 2 if one == 1 else len(HALVES)
            self.agreed = struct.pack("<HBBIHHHHHII", 1, one, 1, self.INTERVAL, 0, 0, 0, 0, 0, size, 2000)
            self.agreed = self.agreed.ljust(34, b"\0")
            return b""
        if (to, request) == (0xA1, 0x81):
            return self.agreed
        return super().control(to, request, value, index, data)

    def attend(self, kind, number, body):
        if kind == 9:
            self.way = body[1]
            self.is_sending = False
            self.introduce_points()
            self.send(11, number, bytes([SUCCESS, body[0], body[1]]))
        elif kind == 12:
            self.send(14, number, bytes([SUCCESS, body[0]]))
            self.is_sending = True
            threading.Thread(target=self.film, args=(self.connection,), daemon=True).start()
        elif kind == 13:
            self.is_sending = False
            self.send(14, number, bytes([SUCCESS, body[0]]))
        else:
            super().attend(kind, number, body)

    def film(self, connection):
        """A packet in each millisecond, by tens, with something or only with its head."""
        load = min(self.WAYS.get(self.way, 0), struct.unpack_from("<I", self.agreed, 22)[0])
        is_raw = self.agreed[2] == 1
        number, count, packets = 0, 0, collections.deque()
        start = time.monotonic()
        try:
            while self.is_sending and self.connection is connection:
                block = b""
                for _ in range(10):
                    if not packets and count * 1000 * 10 >= number * self.INTERVAL:
                        image = self.image(number) if is_raw else HALVES
                        pieces = [image[at:at + load - 2] for at in range(0, len(image), load - 2)]
                        for at, piece in enumerate(pieces, 1):
                            packets.append(bytes([2, 0x80 | number & 1 | (at == len(pieces)) << 1]) + piece)
                        number += 1
                    data = packets.popleft() if packets else b""
                    block += struct.pack("<IIQBBH", 102, 4 + len(data), count, 0x81, SUCCESS, len(data)) + data
                    count += 1
                connection.sendall(block)
                time.sleep(max(0, start + count / 1000 - time.monotonic()))
        except OSError:
            pass

    def image(self, number):
        data = bytearray(b"\x80" * (self.WIDTH * self.HEIGHT * 2))
        for y in range(self.HEIGHT):
            at = y * self.WIDTH * 2
            data[at:at + self.WIDTH * 2:2] = bytes((x + y + number) & 0xFF for x in range(self.WIDTH))
        return bytes(data)


KNOWN = [("pad", Pad), ("loop", Loop), ("both", Both)]
FOREIGN = [("plain", Plain), ("mixed", Mixed)]
CAMERA = [("camera", Camera)]


def arguments(folder, known):
    """Starts them, and says what QEMU needs to have them."""
    command = ["-device", "qemu-xhci,id=usb"]
    for port, (name, make) in enumerate(known, 1):
        path = folder / f"usb-{name}"
        make(path)
        command += ["-chardev", f"socket,id=line-{name},path={path}",
                    "-device", f"usb-redir,id={name},chardev=line-{name},bus=usb.0,port={port}"]
    return command


def plug(folder, name, port, turn):
    """What QEMU has to be told to plug in again one that was unplugged. It also closed its line, and it
    does not let another one have the same name."""
    return (f"chardev-add socket,id=line-{name}-{turn},path={folder / f'usb-{name}'}\n"
            f"device_add usb-redir,id={name},chardev=line-{name}-{turn},bus=usb.0,port={port}")
