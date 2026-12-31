//! Wifi, through `wlanapi.dll`. Only in windrost, and with the made-up card of `xtask/src/air.rs`: it
//! comes into its networks, which are protected in each of the ways, and out of them.

use ordenes::wlan::{Card, Guid, network_name, reason, text};
use std::ffi::c_void;
use std::process::Command;
use std::ptr::null;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

const PASSWORD: &str = "contrasena";
const CASA: u8 = 101;
const CASA_5: u8 = 102;
const ESTUDIO: u8 = 103;
const PLAZA: u8 = 104;
const SECRETA: u8 = 105;

#[repr(C)]
struct Message {
    source: u32,
    code: u32,
    card: Guid,
    size: u32,
    data: *const u8,
}

#[repr(C)]
struct Parameters {
    mode: u32,
    profile: *const u16,
    name: *const c_void,
    points: *const c_void,
    kind: u32,
    flags: u32,
}

type Callback = extern "system" fn(*const Message, usize);

#[link(name = "wlanapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn WlanCloseHandle(handle: usize, reserved: usize) -> u32;
    fn WlanConnect(
        handle: usize,
        card: *const Guid,
        wanted: *const Parameters,
        reserved: usize,
    ) -> u32;
    fn WlanOpenHandle(
        version: u32,
        reserved: usize,
        negotiated: *mut u32,
        handle: *mut usize,
    ) -> u32;
    fn WlanRegisterNotification(
        handle: usize,
        sources: u32,
        ignores_repeated: i32,
        callback: Option<Callback>,
        context: usize,
        reserved: usize,
        previous: *mut u32,
    ) -> u32;
    fn WlanSetInterface(
        handle: usize,
        card: *const Guid,
        what: u32,
        size: u32,
        data: *const u32,
        reserved: usize,
    ) -> u32;
}

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn IcmpCreateFile() -> u64;
    fn IcmpCloseHandle(socket: u64) -> i32;
    fn IcmpSendEcho(
        socket: u64,
        to: u32,
        data: *const u8,
        size: u16,
        options: u64,
        reply: *mut u8,
        room: u32,
        timeout: u32,
    ) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
}

/// Those of the connections: what has happened, why and in which profile.
static NOTICES: Mutex<Vec<(u32, u32, String)>> = Mutex::new(Vec::new());

extern "system" fn take(message: *const Message, context: usize) {
    const REASON: usize = 560;
    assert_eq!(context, 7);
    // SAFETY: it is of `wlanapi.dll`, which says how much there is.
    unsafe {
        let message = &*message;
        if ![9, 10, 11, 21].contains(&message.code) || message.source != 8 {
            return;
        }
        assert_eq!(message.size, 572);
        let units = message.data.add(4).cast::<[u16; 256]>().read_unaligned();
        let reason = message.data.add(REASON).cast::<u32>().read_unaligned();
        let mut all = NOTICES.lock().unwrap();
        all.push((message.code, reason, text(&units)));
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn open() -> Card {
    Card::open().unwrap_or_else(|failure| panic!("{}", failure.text))
}

fn wait(what: &str, is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        if start.elapsed() > Duration::from_secs(40) {
            let state = Card::open().ok().map(|card| card.state);
            let all = notices();
            panic!(
                "no llega: {what}; estado {state:?}, dirección {:?}, avisos {all}",
                address()
            );
        }
        sleep(Duration::from_millis(100));
    }
}

fn echo(network: u8) -> bool {
    let mut reply = [0u64; 32];
    let to = u32::from_ne_bytes([192, 168, network, 1]);
    // SAFETY: that is how much fits in the answer.
    unsafe {
        let socket = IcmpCreateFile();
        let place = reply.as_mut_ptr().cast();
        let count = IcmpSendEcho(socket, to, b"hola".as_ptr(), 4, 0, place, 256, 3000);
        IcmpCloseHandle(socket);
        count == 1 && reply[0] as u32 == to && reply[0] >> 32 == 0
    }
}

/// The network of the address that it has been given.
fn address() -> Option<u8> {
    let found = ordenes::network::information().ok()??;
    let [192, 168, network, 50] = found.address else {
        return None;
    };
    Some(network)
}

/// Waits to be in one of those networks, with everything that it takes.
fn arrive(what: &str, networks: &[u8]) {
    wait(what, || {
        address().is_some_and(|one| networks.contains(&one)) && open().state == 1
    });
    let network = address().unwrap();
    println!("{what}: dentro, eco: {}", echo(network));
}

fn show_current() {
    let current = open().current().ok().flatten().expect("no hay conexión");
    println!(
        "  «{}» de «{}», cómo: {}, protección: {} {}, señal: {}",
        network_name(current.name_size, &current.name),
        text(&current.profile),
        current.mode,
        current.authentication,
        current.cipher,
        current.quality
    );
}

fn notices() -> String {
    // The last ones may be on their way.
    sleep(Duration::from_millis(500));
    let all = std::mem::take(&mut *NOTICES.lock().unwrap());
    let all = all
        .iter()
        .map(|(code, reason, name)| format!("{code}/{reason}/{name}"));
    all.collect::<Vec<_>>().join(" ")
}

fn profile(name: &str, network: &str, way: &str, password: Option<&str>, more: &str) -> String {
    let key = password.map_or(String::new(), |password| {
        format!(
            "<sharedKey><keyType>passPhrase</keyType><protected>false</protected>\
             <keyMaterial>{password}</keyMaterial></sharedKey>"
        )
    });
    let cipher = if password.is_some() { "AES" } else { "none" };
    format!(
        "<?xml version=\"1.0\"?>\
         <WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\
         <name>{name}</name><SSIDConfig><SSID><name>{network}</name></SSID>{more}</SSIDConfig>\
         <connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         <MSM><security><authEncryption><authentication>{way}</authentication>\
         <encryption>{cipher}</encryption><useOneX>false</useOneX></authEncryption>{key}\
         </security></MSM></WLANProfile>"
    )
}

fn save(xml: &str) -> String {
    match open().set_profile(xml) {
        Ok(()) => "guardado".into(),
        Err(failure) => failure.text,
    }
}

fn connect_once(xml: &str) -> u32 {
    let card = open();
    let xml = wide(xml);
    let wanted = Parameters {
        mode: 1,
        profile: xml.as_ptr(),
        name: null(),
        points: null(),
        kind: 1,
        flags: 0,
    };
    // SAFETY: the text ends in a null.
    unsafe { WlanConnect(card.handle, &card.id, &wanted, 0) }
}

fn turn(is_on: bool) -> u32 {
    const RADIO: u32 = 4;
    let card = open();
    let state = [0, if is_on { 1 } else { 2 }, 0];
    // SAFETY: that is how much there is.
    unsafe { WlanSetInterface(card.handle, &card.id, RADIO, 12, state.as_ptr(), 0) }
}

fn netsh(arguments: &[&str]) {
    println!("> netsh wlan {}", arguments.join(" "));
    let status = Command::new("netsh.exe")
        .arg("wlan")
        .args(arguments)
        .status();
    println!("  sale con {:?}", status.map(|status| status.code()));
}

fn first_time() {
    let card = open();
    println!("tarjeta: «{}», estado {}", card.description, card.state);
    println!("perfiles: {:?}", card.profiles().ok().unwrap());
    let is_heard = || card.networks().is_ok_and(|all| all.len() == 4);
    _ = card.scan();
    wait("las redes", is_heard);
    for one in card.networks().ok().unwrap() {
        println!(
            "red «{}»: {}%, protección {} {}, se puede: {}",
            network_name(one.name_size, &one.name),
            one.quality,
            one.authentication,
            one.cipher,
            one.can_connect
        );
    }
    for one in card.points().ok().unwrap() {
        println!(
            "punto {:02x?}: {} kHz, {} dBm",
            one.mac[5], one.frequency, one.signal
        );
    }

    println!(
        "mala: {}",
        save(&profile("Casa", "Casa", "WPA2PSK", Some("corta"), ""))
    );
    println!(
        "rara: {}",
        save(&profile("Casa", "Casa", "WPA2", Some(PASSWORD), ""))
    );
    println!("rota: {}", save("<WLANProfile>"));
    println!(
        "Casa: {}",
        save(&profile("Casa", "Casa", "WPA2PSK", Some(PASSWORD), ""))
    );
    // On its own, and to the one that is best heard.
    arrive("Casa", &[CASA, CASA_5]);
    println!("  la de 5 GHz: {}", address() == Some(CASA_5));
    show_current();
    println!("avisos: {}", notices());
    println!("cambia la clave de todos.");
    sleep(Duration::from_secs(3));
    println!("eco con la nueva: {}", echo(CASA_5));

    println!(
        "Estudio: {}",
        save(&profile(
            "El estudio",
            "Estudio ñ",
            "WPA3SAE",
            Some(PASSWORD),
            ""
        ))
    );
    _ = open().connect("El estudio");
    arrive("Estudio", &[ESTUDIO]);
    show_current();
    println!("avisos: {}", notices());

    let wrong = profile("Otra", "Estudio ñ", "WPA3SAE", Some("equivocada"), "");
    println!("con mala contraseña: {}", connect_once(&wrong));
    wait("el fallo", || {
        NOTICES.lock().unwrap().iter().any(|one| one.0 == 11)
    });
    let why = NOTICES
        .lock()
        .unwrap()
        .iter()
        .find(|one| one.0 == 11)
        .unwrap()
        .1;
    println!("fallo: {}", reason(why).ok().unwrap());
    // It goes back to one of those that it knows.
    arrive("de vuelta", &[ESTUDIO, CASA_5]);
    _ = open().connect("El estudio");
    arrive("otra vez Estudio", &[ESTUDIO]);
    notices();

    println!("se va Estudio.");
    arrive("la otra conocida", &[CASA_5]);
    println!("avisos: {}", notices());
    println!("la red echa a todos.");
    wait("que lo eche", || {
        NOTICES.lock().unwrap().iter().any(|one| one.0 == 21)
    });
    arrive("vuelve", &[CASA, CASA_5]);

    let plaza = profile("Plaza", "Plaza", "open", None, "");
    println!("abierta, una vez: {}", connect_once(&plaza));
    arrive("Plaza", &[PLAZA]);
    show_current();
    let hidden = "<nonBroadcast>true</nonBroadcast>";
    let hidden = profile("Secreta", "Secreta", "WPA3SAE", Some(PASSWORD), hidden);
    println!("oculta, una vez: {}", connect_once(&hidden));
    arrive("Secreta", &[SECRETA]);
    println!("perfiles: {:?}", open().profiles().ok().unwrap());

    println!("apagar: {}", turn(false));
    wait("que se apague", || address().is_none());
    println!(
        "encendida: {:?}, eco: {}",
        open().is_on().ok(),
        echo(SECRETA)
    );
    println!("redes: {}", open().networks().ok().unwrap().len());
    println!("encender: {}", turn(true));
    arrive("tras encender", &[CASA, CASA_5]);

    netsh(&["show", "interfaces"]);
    netsh(&["show", "networks", "mode=bssid"]);
    netsh(&["show", "profiles"]);
    netsh(&["show", "profiles", "name=Casa", "key=clear"]);
    netsh(&["export", "profile", "name=Casa", r"folder=C:\Temp"]);
    let exported = std::fs::read_to_string(r"C:\Temp\Wi-Fi-Casa.xml").unwrap();
    println!(
        "sin la contraseña a la vista: {}",
        !exported.contains(PASSWORD)
    );
    netsh(&["delete", "profile", "name=Casa"]);
    netsh(&["add", "profile", r"filename=C:\Temp\Wi-Fi-Casa.xml"]);
    netsh(&["disconnect"]);
    sleep(Duration::from_secs(12));
    println!("sigue fuera: {}", address().is_none());
    netsh(&["connect", "name=Casa"]);
    arrive("con netsh", &[CASA, CASA_5]);
    _ = Command::new("ipconfig.exe").arg("/all").status();
    netsh(&["connect", "name=Nadie"]);
    let saved = std::fs::read(r"C:\ProgramData\Microsoft\Wlansvc\Profiles\profiles").unwrap();
    let is_there = saved
        .windows(PASSWORD.len())
        .any(|part| part == PASSWORD.as_bytes());
    println!("contraseña en el disco: {is_there}");
}

fn main() {
    const MARK: &str = r"C:\Temp\wifi.txt";
    const REBOOT: u32 = 2;
    const POWER_OFF: u32 = 8;
    let is_first = !std::fs::exists(MARK).unwrap();
    if is_first {
        let (mut version, mut handle, mut before) = (0, 0, 9);
        // SAFETY: the pointers are valid.
        let status = unsafe {
            WlanOpenHandle(2, 0, &mut version, &mut handle);
            WlanRegisterNotification(handle, 8, 0, Some(take), 7, 0, &mut before)
        };
        println!("avisar: {status}, versión {version}, antes {before}");
        first_time();
        // SAFETY: it was open.
        println!(
            "cerrar: {} {}",
            unsafe { WlanCloseHandle(handle, 0) },
            unsafe { WlanCloseHandle(handle, 0) }
        );
        std::fs::create_dir_all(r"C:\Temp").unwrap();
        std::fs::write(MARK, "").unwrap();
        println!("[ok] wifi");
    } else {
        println!("tras reiniciar: {:?}", open().profiles().ok().unwrap());
        arrive("sola", &[CASA, CASA_5]);
        println!("[ok] wifi, otra vez");
    }
    // SAFETY: it has no requirements.
    unsafe { ExitWindowsEx(if is_first { REBOOT } else { POWER_OFF }, 0) };
}
