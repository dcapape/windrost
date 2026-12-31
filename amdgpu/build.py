"""Builds the graphics driver of the Radeon, `amdgpu.elf`, from the one of Linux.

    python amdgpu/build.py <tools folder> [output folder]

The source is that of OpenBSD, which already carries `amdgpu`, DRM and TTM of Linux with the headers
that they need, all of it with licences that allow it. On top of it goes `port.c`, which is the kernel
that they ask for. The tools folder is the one of `mesa/build.cmd`: it has the compiler, and the source
is downloaded there.
"""
import concurrent.futures
import glob
import os
import re
import shutil
import subprocess
import sys

COMMIT = "121f3159d51e0f2ac08064193aca291de6795c27"
SOURCE = "https://github.com/openbsd/src.git"
HERE = os.path.dirname(os.path.abspath(__file__))

FOLDERS = """
/sys/dev/pci/drm/
!/sys/dev/pci/drm/i915/
!/sys/dev/pci/drm/radeon/
/sys/arch/amd64/include/
/sys/arch/amd64/conf/
/sys/arch/amd64/amd64/bus_dma.c
/sys/arch/amd64/amd64/bus_space.c
/sys/conf/
/sys/dev/firmware/
/sys/dev/i2c/
/sys/kern/kern_task.c
/sys/kern/kern_rwlock.c
/sys/kern/subr_prf.c
/sys/lib/libkern/
/sys/sys/*.h
/sys/uvm/*.h
/sys/crypto/*.h
/sys/net/*.h
/sys/ddb/*.h
/sys/dev/*.h
/sys/dev/acpi/*.h
/sys/dev/ic/*.h
/sys/dev/isa/*.h
/sys/dev/pci/*.h
/sys/dev/rasops/*.h
/sys/dev/usb/*.h
/sys/dev/wscons/*.h
""".split()

# Of the kernel of OpenBSD, what works as it is.
KERNEL = """
kern/kern_task.c kern/kern_rwlock.c kern/subr_prf.c
arch/amd64/amd64/bus_dma.c arch/amd64/amd64/bus_space.c
dev/i2c/i2c_bitbang.c dev/pci/drm/drm_drv.c
""".split() + [
    f"lib/libkern/{name}.c"
    for name in """bcmp bcopy bzero explicit_bzero ffs fls flsl memchr memcmp memcpy memmove memset
    strchr strcmp strlcat strlcpy strlen strncasecmp strncmp strncpy strnlen strnstr strrchr""".split()
]

# What `port.c` does in another way.
RENAMED = {
    "subr_prf": ["printf", "vprintf", "panic", "__assert"],
    "bus_space": ["bus_space_map", "bus_space_unmap"],
    "amdgpu_drv": ["drm_client_setup"],
    # They ask through two registers, which a chip made of memory cannot do.
    "amdgpu_device": ["amdgpu_device_vram_access", "amdgpu_device_indirect_rreg",
                      "amdgpu_device_indirect_wreg"],
    # It counts for all the threads together.
    "dc_fpu": ["dc_assert_fp_enabled", "dc_fpu_begin", "dc_fpu_end"],
}

# Cards and parts that are left out: those of other makers, very old ones, and tests.
LEFT_OUT = r"i915|radeon|apple/|rockchip|agp|mipi_dsi|amdgpu_si|dce60|_cik"

# How many of each device there would be, which `config` writes.
COUNTS = dict.fromkeys(
    """acpi vga efifb bios agp intagp wsdisplay inteldrm radeondrm i2c ksmn isa pcppi kstat audio
    apldcp bpfilter acpipwrres rasops_glue wskbd wsmux isadma isapnp kcov dt""".split(), 0)
COUNTS.update(acpi=1, drm=1, pci=1, rasops_glue=1)

# Limits of the version of OpenBSD, and that there is more than one processor.
OPTIONS = """--target=x86_64-unknown-openbsd -nostdinc -std=gnu11 -O2 -w -c
-D_KERNEL -D__amd64__ -DMULTIPROCESSOR -DDIAGNOSTIC -DMAXUSERS=80 -DNO_PROPOLICE
-Werror=implicit-function-declaration -Werror=incompatible-pointer-types -Werror=int-conversion
-ffreestanding -mcmodel=kernel -mno-red-zone -fno-stack-protector -fno-pie -fno-pic
-fno-strict-aliasing -fwrapv -ffunction-sections -fdata-sections -fno-builtin-printf""".split()

# Above the kernel of windrost, in the same two last GiB.
SCRIPT = """
ENTRY(mios_driver)
PHDRS { text PT_LOAD FLAGS(5); rodata PT_LOAD FLAGS(4); data PT_LOAD FLAGS(6); }
SECTIONS {
    . = 0xffffffffa0000000;
    .text : { *(.text .text.*) } :text
    . = ALIGN(4096);
    .rodata : { *(.rodata .rodata.* .openbsd.randomdata*) } :rodata
    . = ALIGN(4096);
    .data : { *(.data .data.*) } :data
    .bss : { *(.bss .bss.*) *(COMMON) } :data
    /DISCARD/ : { *(.eh_frame*) *(.note*) *(.comment) }
}
"""


def run(*command, **options):
    return subprocess.run(command, capture_output=True, text=True, errors="replace", **options)


def replace(text, old, new):
    if text.count(old) != 1:
        sys.exit(f"the source has changed: {old!r}")
    return text.replace(old, new)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf8", newline="\n") as file:
        file.write(text)


def read(path):
    with open(path, encoding="utf8", errors="replace") as file:
        return file.read()


def fetch(folder):
    def git(*command):
        result = run("git", "-c", "core.longpaths=true", "-C", folder, *command)
        if result.returncode:
            sys.exit(result.stderr)
        return result.stdout.strip()

    if not os.path.isdir(folder):
        os.makedirs(folder)
        git("init", "--quiet")
        git("config", "core.longpaths", "true")
        git("config", "core.autocrlf", "false")
        git("remote", "add", "origin", SOURCE)
        git("config", "remote.origin.promisor", "true")
        git("config", "remote.origin.partialclonefilter", "blob:none")
    git("sparse-checkout", "set", "--no-cone", *FOLDERS)
    if not os.path.isdir(folder + "/sys") or git("rev-parse", "HEAD") != COMMIT:
        git("fetch", "--quiet", "--depth", "1", "--filter=blob:none", "origin", COMMIT)
        git("checkout", "--quiet", "--detach", COMMIT)


def notices(files):
    """The first comment of each file, once."""
    found = {}
    for file in files:
        comment = re.search(r"/\*.*?\*/", read(file), re.S)
        if comment and re.search("copyright|public domain", comment[0], re.I):
            text = re.sub(r"\$OpenBSD.*?\$", "", comment[0])
            found.setdefault(re.sub(r"\s+", " ", text), text)
    return "\n\n".join(found.values()) + "\n"


def main():
    tools = os.path.abspath(sys.argv[1]).replace("\\", "/")
    output = os.path.abspath(sys.argv[2] if len(sys.argv) > 2 else HERE + "/../third_party/amdgpu")
    here = HERE.replace("\\", "/")
    found = glob.glob(tools + "/llvm-mingw-*/bin/clang.exe") or [shutil.which("clang")]
    if not found[0]:
        sys.exit("there is no clang: run mesa/build.cmd first")
    binaries = os.path.dirname(found[0])
    source = tools + "/openbsd-drm"
    fetch(source)
    system = source + "/sys"
    objects = tools + "/amdgpu-build"
    made = objects + "/include"
    # If this file changes, everything is built again; if not, only the files that do.
    stamp = objects + "/stamp"
    if not os.path.exists(stamp) or os.path.getmtime(stamp) < os.path.getmtime(__file__):
        shutil.rmtree(objects, ignore_errors=True)

    for name, count in COUNTS.items():
        write(f"{made}/{name}.h", f"#define N{name.upper()} {count}\n")
    for header in glob.glob(system + "/arch/amd64/include/*.h"):
        name = os.path.basename(header)
        write(f"{made}/machine/{name}", f"#include <amd64/include/{name}>\n")
    # The processor and the thread are asked of windrost, which uses for itself the register where OpenBSD
    # has them.
    write(f"{made}/machine/cpu.h", """#include <amd64/include/cpu.h>
#undef curcpu
struct cpu_info *port_curcpu(void);
#define curcpu() port_curcpu()
""")
    write(f"{made}/sys/systm.h", replace(
        read(system + "/sys/systm.h"), "#define curproc curcpu()->ci_curproc",
        "struct proc *port_curproc(void);\n#define curproc port_curproc()"))

    makefile = read(system + "/arch/amd64/conf/Makefile.amd64")
    includes = re.search(r"^INCLUDES=(.*)$", makefile.replace("\\\n", " "), re.M)[1]
    includes = includes.replace("-nostdinc", "").replace("$S", system)
    includes = [f"-I{made}", f"-I{here}", *includes.replace("${.OBJDIR}", made).split()]
    with_floats = set(re.findall(
        r"^(\S+)\.o: \S+\n\t\$\{NORMAL_C\} \$\{HARDFLOAT_CFLAGS\}", makefile, re.M)) | {"float"}

    files = [f"{system}/{name}" for name in KERNEL]
    for line in read(system + "/dev/pci/drm/files.drm").splitlines():
        words = line.split()
        if words[:1] == ["file"] and not re.search(LEFT_OUT, " ".join(words[1:])):
            files.append(f"{system}/{words[1]}")
    files += [f"{here}/port.c", f"{here}/driver.c",
              f"{here}/program.c", f"{here}/pretend.c",
              f"{here}/screen.c", f"{here}/pretend_screen.c", f"{here}/float.c",
              f"{here}/pretend_modes.c", f"{here}/pretend_chip.c"]

    # What nobody should call: if someone does, it says what it is.
    missing = """
int cpu_sev_guestmode, msgbufmapped, hw_power = 1;
void *msgbufp, *constty;
char *hw_prod, *hw_vendor, *hw_ver;
long netlock[16];
void rasops_claim_framebuffer(long base, long size, void *device) {}
"""
    missing += "void port_missing(const char *) __attribute__((noreturn));\n"
    for name in read(here + "/missing.txt").split():
        missing += f'void {name}(void) {{ port_missing("{name}"); }}\n'
    write(objects + "/missing.c", missing)
    files.append(objects + "/missing.c")

    def compile_one(file):
        name = os.path.basename(file)[:-2]
        floats = "-msse -msse2" if name in with_floats else "-mno-sse -mno-sse2 -mno-mmx -mno-avx"
        renamed = [f"-D{old}=openbsd_{old}" for old in RENAMED.get(name, [])]
        target = objects + "/" + re.sub(r"\W", "_", os.path.relpath(file[:-2], tools)) + ".o"
        if os.path.exists(target) and not file.startswith((here, objects)):
            return target, 0, ""
        result = run(found[0], *OPTIONS, *renamed, *floats.split(), *includes, "-o", target, file)
        return target, result.returncode, result.stderr

    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        results = list(pool.map(compile_one, files))
    errors = [text for _, code, text in results if code]
    if errors:
        sys.exit("\n".join(errors)[:20000] + f"\n{len(errors)} of {len(files)} files fail")

    write(stamp, "")
    write(objects + "/link.ld", SCRIPT)
    write(objects + "/objects.txt", "\n".join(target for target, _, _ in results))
    os.makedirs(output, exist_ok=True)
    result = run(
        binaries + "/ld.lld.exe" if os.name == "nt" else "ld.lld", "-m", "elf_x86_64", "-static",
        "--gc-sections", "-z", "max-page-size=4096", "--strip-debug", "--error-limit=0",
        "-T", objects + "/link.ld", "-Map", objects + "/amdgpu.map",
        "-o", output + "/amdgpu.elf", "@" + objects + "/objects.txt")
    if result.returncode:
        sys.exit(result.stderr)
    write(output + "/LICENSE.txt", f"""The driver of the Radeon, amdgpu.elf, is made of:

- amdgpu, DRM and TTM of Linux, with the changes of OpenBSD, and pieces of the kernel of OpenBSD.
  Their source: {SOURCE}, commit {COMMIT}, folder sys/. Each file has its licence at the
  beginning: they are the MIT licence and others like it (BSD, ISC).
- The layer in the folder amdgpu/ of windrost, under the same licence as windrost.

The notices of the authors:

""" + notices(files))
    print(f"{len(files)} files, {os.path.getsize(output + '/amdgpu.elf') >> 10} KiB")


main()
