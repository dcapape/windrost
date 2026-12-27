use core::arch::asm;
use core::arch::x86_64::{__cpuid, __cpuid_count};

const RFLAGS_IF: u64 = 1 << 9;
pub const MSR_GS_BASE: u32 = 0xC000_0101;

pub fn interrupts_enabled() -> bool {
    let flags: u64;
    // SAFETY: solo lee RFLAGS.
    unsafe { asm!("pushfq", "pop {}", out(reg) flags, options(preserves_flags)) };
    flags & RFLAGS_IF != 0
}

// `cli` y `sti` llevan implícita una barrera de memoria para el compilador (no
// declaran `nomem`): lo que protegen no puede salirse de entre las dos.

pub fn disable_interrupts() {
    // SAFETY: no toca memoria ni registros.
    unsafe { asm!("cli", options(nostack)) };
}

/// # Safety
/// La IDT debe estar cargada y no puede haber ningún `SpinLock` tomado.
pub unsafe fn enable_interrupts() {
    unsafe { asm!("sti", options(nostack)) };
}

/// Espera a la siguiente interrupción.
///
/// # Safety
/// Las mismas condiciones que `enable_interrupts`.
pub unsafe fn wait_for_interrupt() {
    // `sti` no surte efecto hasta después de la instrucción siguiente: no puede
    // colarse una interrupción antes del `hlt`.
    unsafe { asm!("sti", "hlt", options(nostack)) };
}

pub fn halt() -> ! {
    loop {
        // SAFETY: detener la CPU no toca memoria.
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) };
    }
}

/// Dirección que causó el último fallo de página.
pub fn cr2() -> u64 {
    let value;
    // SAFETY: solo lee CR2.
    unsafe { asm!("mov {}, cr2", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value
}

/// Dirección física de la tabla de páginas activa.
pub fn cr3() -> u64 {
    let value: u64;
    // SAFETY: solo lee CR3.
    unsafe { asm!("mov {}, cr3", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value & 0x000F_FFFF_FFFF_F000
}

/// Olvida la traducción guardada de una página.
pub fn flush_page(virt: u64) {
    // SAFETY: vaciar una entrada de la TLB nunca invalida memoria válida.
    unsafe { asm!("invlpg [{}]", in(reg) virt, options(nostack, preserves_flags)) };
}

/// # Safety
/// El registro debe existir en esta CPU.
pub unsafe fn read_msr(msr: u32) -> u64 {
    let (low, high): (u32, u32);
    unsafe {
        asm!("rdmsr", in("ecx") msr, out("eax") low, out("edx") high,
            options(nomem, nostack, preserves_flags))
    };
    (high as u64) << 32 | low as u64
}

/// # Safety
/// El registro debe existir y admitir el valor.
pub unsafe fn write_msr(msr: u32, value: u64) {
    unsafe {
        asm!("wrmsr", in("ecx") msr, in("eax") value as u32, in("edx") (value >> 32) as u32,
            options(nostack, preserves_flags))
    };
}

/// # Safety
/// `root` debe ser una tabla raíz con la mitad alta del núcleo.
pub unsafe fn set_cr3(root: u64) {
    unsafe { asm!("mov cr3, {}", in(reg) root, options(nostack, preserves_flags)) };
}

/// Olvida todas las traducciones guardadas. Ninguna página está marcada como global, así
/// que basta con volver a cargar la raíz.
pub fn flush_all() {
    // SAFETY: es la raíz que ya estaba activa.
    unsafe { set_cr3(cr3()) };
}

/// Dirección base de GS mientras se está en el núcleo.
///
/// # Safety
/// Debe ser la del `Processor` de este procesador.
pub unsafe fn set_kernel_gs(base: u64) {
    unsafe { write_msr(MSR_GS_BASE, base) };
}

/// La que tendrá al volver al modo usuario: el bloque de entorno del hilo.
pub fn set_user_gs(base: u64) {
    const MSR_KERNEL_GS_BASE: u32 = 0xC000_0102;
    // SAFETY: el núcleo no usa ese valor; `swapgs` lo pone al salir.
    unsafe { write_msr(MSR_KERNEL_GS_BASE, base) };
}

/// Contador que avanza siempre al mismo ritmo.
pub fn timestamp() -> u64 {
    // SAFETY: todas las CPU de 64 bits lo tienen.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// Activa SSE, que todo programa de 64 bits da por hecho, y prohíbe al núcleo
/// ejecutar o tocar memoria de usuario, si la CPU sabe hacerlo.
///
/// # Safety
/// Antes de ejecutar código de usuario.
pub unsafe fn enable_user_features() {
    const CR0_MONITOR: u64 = 1 << 1;
    const CR0_EMULATION: u64 = 1 << 2;
    const CR0_NUMERIC_ERROR: u64 = 1 << 5;
    const CR4_FXSAVE: u64 = 1 << 9;
    const CR4_SIMD_EXCEPTIONS: u64 = 1 << 10;
    const CR4_SMEP: u64 = 1 << 20;
    const CR4_SMAP: u64 = 1 << 21;

    let features = if __cpuid(0).eax >= 7 {
        __cpuid_count(7, 0).ebx
    } else {
        0
    };
    unsafe {
        let (mut cr0, mut cr4): (u64, u64);
        asm!("mov {}, cr0", "mov {}, cr4", out(reg) cr0, out(reg) cr4);
        cr0 = cr0 & !CR0_EMULATION | CR0_MONITOR | CR0_NUMERIC_ERROR;
        cr4 |= CR4_FXSAVE | CR4_SIMD_EXCEPTIONS;
        if features & 1 << 7 != 0 {
            cr4 |= CR4_SMEP;
        }
        if features & 1 << 20 != 0 {
            cr4 |= CR4_SMAP;
        }
        asm!("mov cr0, {}", "mov cr4, {}", in(reg) cr0, in(reg) cr4);
    }
}

/// Registros x87 y SSE de un hilo de usuario. El núcleo no los usa, así que solo
/// se guardan al cambiar de hilo.
#[derive(Clone)]
#[repr(C, align(16))]
pub struct FpuState([u8; 512]);

impl FpuState {
    /// Estado inicial de un proceso de Windows de 64 bits.
    pub fn new() -> Self {
        let mut state = [0; 512];
        state[..2].copy_from_slice(&0x027F_u16.to_le_bytes()); // FCW
        state[24..28].copy_from_slice(&0x1F80_u32.to_le_bytes()); // MXCSR
        Self(state)
    }

    /// A partir de un `CONTEXT`, que puede traer cualquier cosa.
    pub fn from_bytes(mut state: [u8; 512], mxcsr: u32) -> Self {
        // Los bits reservados harían fallar a `fxrstor`.
        state[24..28].copy_from_slice(&(mxcsr & 0xFFBF).to_le_bytes());
        Self(state)
    }

    pub fn into_bytes(self) -> [u8; 512] {
        self.0
    }

    pub fn mxcsr(&self) -> u32 {
        u32::from_le_bytes([self.0[24], self.0[25], self.0[26], self.0[27]])
    }

    pub fn save(&mut self) {
        // SAFETY: son 512 bytes alineados a 16.
        unsafe { asm!("fxsave64 [{}]", in(reg) &raw mut self.0, options(nostack)) };
    }

    pub fn restore(&self) {
        // SAFETY: el contenido viene de `new` o de `save`.
        unsafe { asm!("fxrstor64 [{}]", in(reg) &raw const self.0, options(nostack)) };
    }
}
