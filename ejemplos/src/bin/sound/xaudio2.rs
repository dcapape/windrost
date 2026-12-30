//! XAudio2: buffers that follow one another without a gap, loops, filters, effects, voices that go
//! through others, and X3DAudio.

use crate::com::{Guid, Object, call, check, guid};
use crate::{Result, tone};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

#[link(name = "xaudio2_9", kind = "raw-dylib")]
unsafe extern "system" {
    fn XAudio2Create(target: *mut Object, flags: u32, processor: u32) -> i32;
    fn CreateAudioVolumeMeter(target: *mut Object) -> i32;
    fn CreateAudioReverb(target: *mut Object) -> i32;
    fn CreateFX(class: *const Guid, target: *mut Object, data: *const c_void, size: u32) -> i32;
    fn X3DAudioInitialize(speakers: u32, speed: f32, handle: *mut [u32; 5]) -> i32;
    fn X3DAudioCalculate(
        handle: *const [u32; 5],
        listener: *const Listener,
        emitter: *const Emitter,
        flags: u32,
        settings: *mut Settings,
    );
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: usize, name: *const i8) -> usize;
    fn LoadLibraryA(name: *const i8) -> usize;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateInstance(
        class: *const Guid,
        outer: usize,
        context: u32,
        id: *const Guid,
        object: *mut Object,
    ) -> i32;
    fn CoInitializeEx(reserved: usize, model: u32) -> i32;
}

const OLD_CLASS: Guid = guid(0x5A508685_A254_4FBA_9B82_9A24B00306AF);
const OLD: Guid = guid(0x8BCF1F58_9FE7_4583_8AC6_E2ADC465C8BB);
const EQUALIZER: Guid = guid(0xF5E01117_D6C4_485A_A3F5_695196F3DBFA);

const RATE: u32 = 48_000;
const HAS_FILTER: u32 = 8;
const END_OF_STREAM: u32 = 0x40;

#[repr(C, packed)]
struct Buffer {
    flags: u32,
    bytes: u32,
    data: *const c_void,
    start: u32,
    length: u32,
    loop_start: u32,
    loop_length: u32,
    loops: u32,
    context: usize,
}

#[repr(C, packed)]
struct Send {
    flags: u32,
    voice: Object,
}

#[repr(C, packed)]
struct Sends {
    count: u32,
    all: *const Send,
}

#[repr(C, packed)]
struct Effect {
    object: Object,
    is_enabled: i32,
    channels: u32,
}

#[repr(C, packed)]
struct Effects {
    count: u32,
    all: *const Effect,
}

#[repr(C, packed)]
struct State {
    context: usize,
    queued: u32,
    played: u64,
}

/// `XAUDIO2FX_VOLUMEMETER_LEVELS`.
#[repr(C, packed)]
struct Levels(*mut f32, *mut f32, u32);

/// What it is told, and the parts that it still has to give.
#[repr(C)]
struct Listening {
    table: *const [*const c_void; 7],
    starts: AtomicU32,
    ends: AtomicU32,
    loops: AtomicU32,
    is_over: AtomicBool,
    voice: AtomicUsize,
    /// The next part, of those of `parts`, that it queues when another one ends.
    next: AtomicUsize,
    parts: Vec<Vec<i16>>,
}

unsafe extern "system" fn before(_: &Listening, _: u32) {}
unsafe extern "system" fn after(_: &Listening) {}
unsafe extern "system" fn over(this: &Listening) {
    this.is_over.store(true, SeqCst);
}
unsafe extern "system" fn started(this: &Listening, _: usize) {
    this.starts.fetch_add(1, SeqCst);
}
unsafe extern "system" fn ended(this: &Listening, _: usize) {
    this.ends.fetch_add(1, SeqCst);
    // The next one arrives when there is nothing else queued: there must not be a gap.
    let next = this.next.fetch_add(1, SeqCst);
    if let Some(part) = this.parts.get(next) {
        let is_last = next + 1 == this.parts.len();
        let voice = this.voice.load(SeqCst) as Object;
        _ = unsafe { submit(voice, part, is_last, 0, next) };
    }
}
unsafe extern "system" fn looped(this: &Listening, _: usize) {
    this.loops.fetch_add(1, SeqCst);
}
unsafe extern "system" fn failed(_: &Listening, _: usize, _: i32) {}

impl Listening {
    fn new(parts: Vec<Vec<i16>>) -> Box<Self> {
        let table = Box::new([
            before as *const c_void,
            after as *const c_void,
            over as *const c_void,
            started as *const c_void,
            ended as *const c_void,
            looped as *const c_void,
            failed as *const c_void,
        ]);
        Box::new(Self {
            table: Box::leak(table),
            starts: AtomicU32::new(0),
            ends: AtomicU32::new(0),
            loops: AtomicU32::new(0),
            is_over: AtomicBool::new(false),
            voice: AtomicUsize::new(0),
            next: AtomicUsize::new(1),
            parts,
        })
    }
}

fn format(rate: u32, channels: u16) -> [u16; 9] {
    let each = rate * channels as u32 * 2;
    let halves = |number: u32| [number as u16, (number >> 16) as u16];
    let ([a, b], [c, d]) = (halves(rate), halves(each));
    [1, channels, a, b, c, d, channels * 2, 16, 0]
}

fn samples(pitch: u32, rate: u32, milliseconds: u32) -> Vec<i16> {
    let count = (rate * milliseconds / 1000) as usize;
    let sample = |at| (tone(pitch, rate, at) * 32767.0).round() as i16;
    (0..count).map(sample).collect()
}

unsafe fn submit(
    voice: Object,
    samples: &[i16],
    is_last: bool,
    loops: u32,
    context: usize,
) -> Result {
    let buffer = Buffer {
        flags: if is_last { END_OF_STREAM } else { 0 },
        bytes: size_of_val(samples) as u32,
        data: samples.as_ptr().cast(),
        start: 0,
        length: 0,
        loop_start: 0,
        loop_length: 0,
        loops,
        context,
    };
    let status = unsafe { call!(voice, 21, &buffer => *const Buffer, 0 => usize) };
    check("SubmitSourceBuffer", status)
}

/// A source of one channel with 16 bits.
unsafe fn source(
    audio: Object,
    rate: u32,
    flags: u32,
    listening: Option<&Listening>,
    sends: *const Sends,
    effects: *const Effects,
) -> Result<Object> {
    let mut voice: Object = null_mut();
    let format = format(rate, 1);
    let listening = listening.map_or(null(), |one| one as *const Listening);
    unsafe {
        let status = call!(audio, 5, &mut voice => *mut Object, format.as_ptr() => *const u16,
            flags => u32, 2.0 => f32, listening => *const Listening, sends => *const Sends,
            effects => *const Effects);
        check("CreateSourceVoice", status)?;
    }
    Ok(voice)
}

unsafe fn destroy(voice: Object) {
    unsafe { call!(voice, 18) };
}

unsafe fn state(voice: Object) -> State {
    let mut state = State {
        context: 0,
        queued: 0,
        played: 0,
    };
    unsafe { call!(voice, 25, &mut state => *mut State, 0 => u32) };
    state
}

/// Plays what it has queued to the end, and leaves a silence after it.
unsafe fn play(voice: Object) -> Result {
    unsafe {
        check("Start", call!(voice, 19, 0 => u32, 0 => u32))?;
        for _ in 0..1000 {
            if state(voice).queued == 0 {
                // What was mixed last still has to be heard.
                std::thread::sleep(Duration::from_millis(200));
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Err("no acaba nunca".into())
}

/// The way most games play a sound.
unsafe fn plain(
    audio: Object,
    pitch: u32,
    milliseconds: u32,
    change: impl Fn(Object) -> Result,
) -> Result {
    unsafe {
        let voice = source(audio, RATE, 0, None, null(), null())?;
        let samples = samples(pitch, RATE, milliseconds);
        submit(voice, &samples, true, 0, 0)?;
        change(voice)?;
        play(voice)?;
        destroy(voice);
    }
    Ok(())
}

/// Blocks of ADPCM with a tone, encoded in the simplest way: with the first weights.
fn encode(samples: &[i16], per_block: usize) -> Vec<u8> {
    const STEPS: [i32; 16] = [
        230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
    ];
    let mut bytes = Vec::new();
    for block in samples.chunks(per_block) {
        let (mut older, mut last, mut step) = (block[0] as i32, block[1] as i32, 64);
        // Predicts with the line through the two before: the second pair of weights.
        bytes.push(1);
        for value in [step, last, older] {
            bytes.extend((value as i16).to_le_bytes());
        }
        let mut half = None;
        for index in 2..per_block {
            let wanted = block.get(index).copied().unwrap_or(0) as i32;
            let guess = (last * 512 - older * 256) / 256;
            let change = (wanted - guess + step / 2).div_euclid(step).clamp(-8, 7);
            let sample = (guess + change * step).clamp(-32_768, 32_767);
            (older, last) = (last, sample);
            let nibble = (change & 15) as u8;
            step = (step * STEPS[nibble as usize] / 256).max(16);
            match half.take() {
                None => half = Some(nibble << 4),
                Some(high) => bytes.push(high | nibble),
            }
        }
    }
    bytes
}

unsafe fn compressed(audio: Object) -> Result {
    const SIZE: usize = 256;
    const FRAMES: usize = 2 + (SIZE - 7) * 2;
    let samples = samples(750, RATE, 415);
    let whole = samples.len() / FRAMES * FRAMES;
    let bytes = encode(&samples[..whole], FRAMES);
    let mut format = [0u16; 25];
    let average = (RATE as usize * SIZE / FRAMES) as u32;
    let rate = [RATE as u16, (RATE >> 16) as u16];
    let average = [average as u16, (average >> 16) as u16];
    let start = [
        2,
        1,
        rate[0],
        rate[1],
        average[0],
        average[1],
        SIZE as u16,
        4,
        32,
        FRAMES as u16,
        7,
    ];
    format[..11].copy_from_slice(&start);
    let weights: [i16; 14] = [
        256, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232,
    ];
    for (to, from) in format[11..].iter_mut().zip(weights) {
        *to = from as u16;
    }
    unsafe {
        let mut voice: Object = null_mut();
        let status = call!(audio, 5, &mut voice => *mut Object, format.as_ptr() => *const u16,
            0 => u32, 2.0 => f32, 0 => usize, 0 => usize, 0 => usize);
        check("CreateSourceVoice", status)?;
        let buffer = Buffer {
            flags: END_OF_STREAM,
            bytes: bytes.len() as u32,
            data: bytes.as_ptr().cast(),
            start: 0,
            length: 0,
            loop_start: 0,
            loop_length: 0,
            loops: 0,
            context: 0,
        };
        let status = call!(voice, 21, &buffer => *const Buffer, 0 => usize);
        check("SubmitSourceBuffer", status)?;
        play(voice)?;
        destroy(voice);
    }
    Ok(())
}

#[repr(C, packed)]
struct Listener {
    front: [f32; 3],
    top: [f32; 3],
    position: [f32; 3],
    velocity: [f32; 3],
    cone: usize,
}

#[repr(C, packed)]
struct Emitter {
    cone: usize,
    front: [f32; 3],
    top: [f32; 3],
    position: [f32; 3],
    velocity: [f32; 3],
    inner: [f32; 2],
    channels: u32,
    radius: f32,
    curves: [usize; 6],
    distance_scale: f32,
    doppler_scale: f32,
}

#[repr(C, packed)]
struct Settings {
    matrix: *mut f32,
    delays: *mut f32,
    from: u32,
    to: u32,
    results: [f32; 8],
}

/// Two metres to the right and in front, coming closer at a tenth of the speed of sound.
unsafe fn space(audio: Object) -> Result {
    let mut handle = [0; 5];
    let mut matrix = [0.0f32; 2];
    let up = [0.0, 1.0, 0.0];
    let front = [0.0, 0.0, 1.0];
    let listener = Listener {
        front,
        top: up,
        position: [0.0; 3],
        velocity: [0.0; 3],
        cone: 0,
    };
    let emitter = Emitter {
        cone: 0,
        front,
        top: up,
        position: [1.2, 0.0, 1.6],
        velocity: [-20.4, 0.0, -27.2],
        inner: [0.0; 2],
        channels: 1,
        radius: 0.0,
        curves: [0; 6],
        distance_scale: 1.0,
        doppler_scale: 1.0,
    };
    let mut settings = Settings {
        matrix: matrix.as_mut_ptr(),
        delays: null_mut(),
        from: 1,
        to: 2,
        results: [0.0; 8],
    };
    unsafe {
        check(
            "X3DAudioInitialize",
            X3DAudioInitialize(3, 340.0, &mut handle),
        )?;
        X3DAudioCalculate(&handle, &listener, &emitter, 0x25, &mut settings);
        let results = settings.results;
        println!(
            "a {:.2} m: matriz {:.3} {:.3}, tono {:.4}, filtro {:.2}",
            results[5], matrix[0], matrix[1], results[3], results[0]
        );
        plain(audio, 900, 400, |voice| {
            let status = call!(voice, 16, 0 => usize, 1 => u32, 2 => u32,
                matrix.as_ptr() => *const f32, 0 => u32);
            check("SetOutputMatrix", status)?;
            // At 900 Hz, with the pitch that it says: 1000.
            check(
                "SetFrequencyRatio",
                call!(voice, 26, results[3] => f32, 0 => u32),
            )
        })
    }
}

/// The reverb goes on after the sound ends. It is not heard: the voice is muted after measuring it.
unsafe fn fading(audio: Object) -> Result {
    unsafe {
        let (mut reverb, mut meter): (Object, Object) = (null_mut(), null_mut());
        check("CreateAudioReverb", CreateAudioReverb(&mut reverb))?;
        check("CreateAudioVolumeMeter", CreateAudioVolumeMeter(&mut meter))?;
        let effects = [reverb, meter].map(|object| Effect {
            object,
            is_enabled: 1,
            channels: 1,
        });
        let chain = Effects {
            count: 2,
            all: effects.as_ptr(),
        };
        let mut middle: Object = null_mut();
        let status = call!(audio, 6, &mut middle => *mut Object, 1 => u32, RATE => u32,
            0 => u32, 0 => u32, 0 => usize, &chain => *const Effects);
        check("CreateSubmixVoice", status)?;
        call!(reverb, 2);
        call!(meter, 2);
        check("SetVolume", call!(middle, 12, 0.0 => f32, 0 => u32))?;
        let peak = || {
            let (mut peak, mut average) = (0.0f32, 0.0f32);
            let mut levels = Levels(&mut peak, &mut average, 1);
            call!(middle, 7, 1 => u32, &mut levels => *mut Levels, 20 => u32);
            peak
        };
        let sends = [Send {
            flags: 0,
            voice: middle,
        }];
        let sends = Sends {
            count: 1,
            all: sends.as_ptr(),
        };
        let voice = source(audio, RATE, 0, None, &sends, null())?;
        let short = samples(800, RATE, 100);
        submit(voice, &short, true, 0, 0)?;
        // It waits 200 ms after the end.
        play(voice)?;
        let soon = peak();
        std::thread::sleep(Duration::from_millis(1500));
        let late = peak();
        println!(
            "la reverberación sigue: {}, y se apaga: {}",
            soon > 0.005,
            late < soon / 20.0
        );
        destroy(voice);
        destroy(middle);
    }
    Ok(())
}

/// The names that games ask for.
unsafe fn names() {
    let names = [
        (c"xaudio2_8.dll", c"XAudio2Create"),
        (c"xaudio2_9redist.dll", c"XAudio2Create"),
        (c"X3DAudio1_7.dll", c"X3DAudioCalculate"),
        (c"XAPOFX1_5.dll", c"CreateFX"),
    ];
    let found = names.iter().filter(|(library, function)| unsafe {
        let module = LoadLibraryA(library.as_ptr());
        module != 0 && GetProcAddress(module, function.as_ptr()) != 0
    });
    println!("otros nombres: {} de {}", found.count(), names.len());
}

/// The interface that games up to 2012 use.
unsafe fn old() -> Result {
    unsafe {
        check("CoInitializeEx", CoInitializeEx(0, 0))?;
        let mut audio: Object = null_mut();
        let status = CoCreateInstance(&OLD_CLASS, 0, 1, &OLD, &mut audio);
        check("CoCreateInstance", status)?;
        check("Initialize", call!(audio, 5, 0 => u32, 1 => u32))?;
        let mut count = 0;
        check("GetDeviceCount", call!(audio, 3, &mut count => *mut u32))?;
        let mut details = [0u16; 534];
        let status = call!(audio, 4, 0 => u32, details.as_mut_ptr() => *mut u16);
        check("GetDeviceDetails", status)?;
        let name = details[256..512].iter().take_while(|&&unit| unit != 0);
        let name: Vec<u16> = name.copied().collect();
        println!(
            "la 2.7: {count} dispositivo, {}",
            String::from_utf16_lossy(&name)
        );
        let mut master: Object = null_mut();
        let status = call!(audio, 10, &mut master => *mut Object, 0 => u32, 0 => u32, 0 => u32,
            0 => u32, 0 => usize);
        check("CreateMasteringVoice", status)?;
        let mut voice: Object = null_mut();
        let format = format(RATE, 1);
        let status = call!(audio, 8, &mut voice => *mut Object, format.as_ptr() => *const u16,
            0 => u32, 2.0 => f32, 0 => usize, 0 => usize, 0 => usize);
        check("CreateSourceVoice", status)?;
        let samples = samples(500, RATE, 300);
        submit(voice, &samples, true, 0, 0)?;
        play(voice)?;
        call!(audio, 2);
    }
    Ok(())
}

pub fn run() -> Result {
    unsafe {
        let mut audio: Object = null_mut();
        check("XAudio2Create", XAudio2Create(&mut audio, 0, 1))?;
        let mut master: Object = null_mut();
        let mut early: Object = null_mut();
        let format_early = format(RATE, 1);
        let status = call!(audio, 5, &mut early => *mut Object, format_early.as_ptr() => *const u16,
            0 => u32, 2.0 => f32, 0 => usize, 0 => usize, 0 => usize);
        println!("una fuente sin salida: {status:#x}");
        let status = call!(audio, 7, &mut master => *mut Object, 0 => u32, 0 => u32, 0 => u32,
            0 => usize, 0 => usize, 6 => u32);
        check("CreateMasteringVoice", status)?;
        let mut details = [0u32; 4];
        call!(master, 0, &mut details => *mut [u32; 4]);
        println!("salida: {} canales a {} Hz", details[2], details[3]);

        // Ten parts, each queued when the one before it ends, at another rate.
        let whole = samples(440, 44_100, 500);
        let parts: Vec<Vec<i16>> = whole.chunks(2205).map(<[i16]>::to_vec).collect();
        let listening = Listening::new(parts);
        let voice = source(audio, 44_100, 0, Some(&listening), null(), null())?;
        listening.voice.store(voice as usize, SeqCst);
        submit(voice, &listening.parts[0], false, 0, 0)?;
        play(voice)?;
        println!(
            "partes: {} empiezan, {} acaban, fin: {}, oídas tras el fin: {}",
            listening.starts.load(SeqCst),
            listening.ends.load(SeqCst),
            listening.is_over.load(SeqCst),
            { state(voice).played }
        );
        destroy(voice);

        // 50 ms, and nine more times.
        let listening = Listening::new(Vec::new());
        let voice = source(audio, RATE, 0, Some(&listening), null(), null())?;
        let short = samples(600, RATE, 50);
        submit(voice, &short, false, 9, 7)?;
        println!("contexto: {}", { state(voice).context });
        play(voice)?;
        println!("vueltas: {}, oídas: {}", listening.loops.load(SeqCst), {
            state(voice).played
        });
        destroy(voice);

        // Volume, sides and pitch, that come into use all at once.
        plain(audio, 800, 600, |voice| {
            check("SetVolume", call!(voice, 12, 0.5 => f32, 3 => u32))?;
            let sides = [0.4f32, 0.8];
            let status = call!(voice, 16, master => Object, 1 => u32, 2 => u32,
                sides.as_ptr() => *const f32, 3 => u32);
            check("SetOutputMatrix", status)?;
            check("SetFrequencyRatio", call!(voice, 26, 2.0 => f32, 3 => u32))?;
            let mut volume = 0.0f32;
            call!(voice, 13, &mut volume => *mut f32);
            print!("volumen antes de aplicarlo: {volume}, ");
            check("CommitChanges", call!(audio, 10, 3 => u32))?;
            call!(voice, 13, &mut volume => *mut f32);
            println!("y después: {volume}");
            Ok(())
        })?;

        // Through another voice at half the rate, with a filter that leaves 0.707 at its cutoff.
        let mut middle: Object = null_mut();
        let status = call!(audio, 6, &mut middle => *mut Object, 1 => u32, 24_000 => u32,
            HAS_FILTER => u32, 0 => u32, 0 => usize, 0 => usize);
        check("CreateSubmixVoice", status)?;
        let sends = [Send {
            flags: 0,
            voice: middle,
        }];
        let sends = Sends {
            count: 1,
            all: sends.as_ptr(),
        };
        let voice = source(audio, RATE, 0, None, &sends, null())?;
        #[repr(C)]
        struct Filter(u32, f32, f32);
        let cutoff = 2.0 * (std::f32::consts::PI * 1000.0 / 24_000.0).sin();
        let filter = Filter(0, cutoff, std::f32::consts::SQRT_2);
        let status = call!(middle, 8, &filter => *const Filter, 0 => u32);
        check("SetFilterParameters", status)?;
        let long = samples(1000, RATE, 400);
        submit(voice, &long, true, 0, 0)?;
        play(voice)?;
        destroy(middle);
        call!(voice, 13, &mut 0.0f32 => *mut f32);
        destroy(voice);
        destroy(middle);

        // An equalizer that raises the tone to double, and one that measures it.
        let (mut equalizer, mut meter): (Object, Object) = (null_mut(), null_mut());
        check("CreateFX", CreateFX(&EQUALIZER, &mut equalizer, null(), 0))?;
        check("CreateAudioVolumeMeter", CreateAudioVolumeMeter(&mut meter))?;
        let effects = [equalizer, meter].map(|object| Effect {
            object,
            is_enabled: 1,
            channels: 1,
        });
        let chain = Effects {
            count: 2,
            all: effects.as_ptr(),
        };
        let voice = source(audio, RATE, 0, None, null(), &chain)?;
        call!(equalizer, 2);
        call!(meter, 2);
        let bands: [[f32; 3]; 4] = [
            [100.0, 1.0, 1.0],
            [700.0, 2.0, 1.0],
            [5000.0, 1.0, 1.0],
            [10_000.0, 1.0, 1.0],
        ];
        let status = call!(voice, 6, 0 => u32, &bands => *const [[f32; 3]; 4], 48 => u32, 0 => u32);
        check("SetEffectParameters", status)?;
        check("SetVolume", call!(voice, 12, 0.5 => f32, 0 => u32))?;
        let long = samples(700, RATE, 400);
        submit(voice, &long, true, 0, 0)?;
        check("Start", call!(voice, 19, 0 => u32, 0 => u32))?;
        std::thread::sleep(Duration::from_millis(200));
        let (mut peak, mut average) = (0.0f32, 0.0f32);
        let mut levels = Levels(&mut peak, &mut average, 1);
        let status = call!(voice, 7, 1 => u32, &mut levels => *mut Levels, 20 => u32);
        check("GetEffectParameters", status)?;
        println!("medido: {peak:.1} de pico y {average:.1} de media");
        play(voice)?;
        destroy(voice);

        compressed(audio)?;
        space(audio)?;

        fading(audio)?;

        let mut data = [0u8; 64];
        call!(audio, 11, &mut data => *mut [u8; 64]);
        println!("fuentes al final: {}", data[40]);
        call!(audio, 2);
        names();
        old()?;
    }
    println!("sonido de XAudio2");
    Ok(())
}
