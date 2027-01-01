//! What the service keeps, and what it says to the programs and to a made-up card.

use wifi::profile::{Profile, Secret, Security, wrong};
use wifi::service::{self, Notice, Refusal, Request, Status};
use wifi::station::{Action, Heard, Key, KeyKind};
use wifi::wire::{self, Joiner, Report, Told};
use wifi::{Band, Channel};

fn profile(security: Security, secret: Secret) -> Profile {
    Profile {
        name: "Casa & <café>".into(),
        network: "Casa ñ".into(),
        is_hidden: false,
        is_automatic: true,
        security,
        secret,
    }
}

#[test]
fn profiles_come_back_the_same() {
    let password = || Secret::Plain(" con espacios & <signos> ".into());
    let sae = |accepts_older| Security::Sae { accepts_older };
    let mut hidden = profile(Security::Open, Secret::None);
    (hidden.is_hidden, hidden.is_automatic) = (true, false);
    hidden.network = vec![0xFF, 0, 1];
    let all = [
        profile(Security::Open, Secret::None),
        profile(Security::Password, password()),
        profile(
            Security::Password,
            Secret::Plain("0123456789abcdef".repeat(4)),
        ),
        profile(sae(true), password()),
        profile(sae(false), Secret::Protected(vec![1, 2, 0xAB])),
        hidden,
    ];
    for one in all {
        assert_eq!(
            Profile::read(&one.write()).as_ref(),
            Ok(&one),
            "{}",
            one.write()
        );
    }
}

/// As the examples of Microsoft write it.
#[test]
fn profile_of_another() {
    let xml = r#"<?xml version="1.0" encoding="US-ASCII"?>
<!-- one -->
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
    <name>SampleWPA2PSK</name>
    <SSIDConfig><SSID><name>SampleWPA2PSK</name></SSID></SSIDConfig>
    <connectionType>ESS</connectionType>
    <connectionMode>auto</connectionMode>
    <autoSwitch>false</autoSwitch>
    <MSM><security>
        <authEncryption>
            <authentication>WPA2PSK</authentication>
            <encryption>AES</encryption>
            <useOneX>false</useOneX>
        </authEncryption>
        <sharedKey><keyType>passPhrase</keyType><protected>false</protected>
            <keyMaterial>doce letras!</keyMaterial></sharedKey>
    </security></MSM>
    <MacRandomization xmlns="urn:x"><enableRandomization>false</enableRandomization></MacRandomization>
</WLANProfile>"#;
    let read = Profile::read(xml).unwrap();
    assert_eq!(read.network, b"SampleWPA2PSK");
    assert_eq!(read.secret, Secret::Plain("doce letras!".into()));

    let change = |from: &str, to: &str| {
        assert!(xml.contains(from));
        Profile::read(&xml.replace(from, to))
    };
    let wrong = [
        ("</MSM>", "", wrong::XML),
        ("<?xml", "algo <?xml", wrong::XML),
        ("doce letras!", "&nada;", wrong::XML),
        (">ESS<", ">IBSS<", wrong::KIND),
        ("doce letras!", "corta", wrong::SIZE),
        ("doce letras!", "contraseña", wrong::CHARACTER),
        (">passPhrase<", ">otra<", wrong::KIND_OF_KEY),
        (">AES<", ">TKIP<", wrong::NOT_COMPATIBLE),
        (">WPA2PSK</auth", ">nada</auth", wrong::WAY),
        ("<useOneX>false", "<useOneX>true", wrong::NOT_COMPATIBLE),
        ("    <name>SampleWPA2PSK</name>", "<name/>", wrong::NAME),
        (
            "<SSID><name>SampleWPA2PSK</name></SSID>",
            "",
            wrong::NETWORK_NAME,
        ),
    ];
    for (from, to, reason) in wrong {
        assert_eq!(change(from, to), Err(reason), "{from} -> {to}");
    }
}

#[test]
fn questions_and_answers() {
    let text = || String::from("año");
    let all = [
        Request::Status,
        Request::Profiles,
        Request::Profile {
            name: text(),
            is_plain: true,
        },
        Request::SetProfile {
            xml: text(),
            overwrites: false,
        },
        Request::DeleteProfile(text()),
        Request::RenameProfile {
            old: text(),
            new: String::new(),
        },
        Request::SetPosition {
            name: text(),
            position: 3,
        },
        Request::Connect {
            profile: text(),
            is_temporary: true,
            only: Some([1, 2, 3, 4, 5, 6]),
        },
        Request::Connect {
            profile: text(),
            is_temporary: false,
            only: None,
        },
        Request::Disconnect,
        Request::SetAutomatic(true),
        Request::Notices(u64::MAX),
    ];
    for one in all {
        let message = one.write();
        assert_eq!(Request::read(&message), Some(one));
        for end in 0..message.len() {
            assert_eq!(Request::read(&message[..end]), None);
        }
    }
    let status = Status {
        is_automatic: true,
        mode: 4,
        profile: text(),
        last: 9,
    };
    assert_eq!(Status::read(&status.write()), Some(status));
    let notice = Notice {
        code: 10,
        reason: 0,
        mode: 1,
        profile: text(),
        network: vec![0, 255],
        is_secure: true,
    };
    let notices = service::write_notices(7, std::slice::from_ref(&notice));
    assert_eq!(service::read_notices(&notices), Some((7, vec![notice])));
    let names = [text(), String::new()];
    assert_eq!(
        service::read_names(&service::write_names(&names)).as_deref(),
        Some(&names[..])
    );
    for answer in [
        Ok(vec![1, 2]),
        Err(Refusal {
            error: 5,
            reason: 6,
        }),
    ] {
        let message = service::write_answer(&answer);
        assert_eq!(service::read_answer(&message), Some(answer));
    }
    let open = profile(Security::Open, Secret::None);
    let sae = profile(
        Security::Sae {
            accepts_older: true,
        },
        Secret::None,
    );
    let known = service::read_known(&service::write_known([&open, &sae].into_iter())).unwrap();
    assert_eq!(
        (&known[0].name, known[1].security),
        (&open.name, sae.security)
    );
    // A count that does not fit.
    assert_eq!(service::read_names(&u32::MAX.to_le_bytes()), None);
}

#[test]
fn messages_of_the_card() {
    let channel = Channel {
        band: Band::Five,
        number: 36,
    };
    let heard = Heard {
        channel,
        signal: -61,
        was_protected: true,
    };
    let reports = [
        Report::Hello([1, 2, 3, 4, 5, 6]),
        Report::Frame(vec![7; 1500], heard),
        Report::Scanned,
        Report::Lost,
    ];
    // Half a message, which has to be skipped, and one byte each time.
    let mut bytes = vec![9, 9];
    reports
        .iter()
        .for_each(|one| bytes.extend(wire::write_report(one)));
    let mut joiner = Joiner::default();
    let mut read = Vec::new();
    for byte in bytes {
        joiner.push(&[byte]);
        read.extend(joiner.take_report());
    }
    assert_eq!(format!("{read:?}"), format!("{reports:?}"));

    let key = Key {
        kind: KeyKind::Group,
        number: 1,
        key: [3; 16],
        signing: None,
        sequence: [4; 6],
    };
    let old_key = Key {
        signing: Some([5; 16]),
        ..key.clone()
    };
    let actions = [
        (Action::Scan(b"red".into()), Told::Scan(b"red".into())),
        (
            Action::Send {
                frame: vec![0xA5; 40],
                is_protected: true,
            },
            Told::Send {
                frame: vec![0xA5; 40],
                is_protected: true,
            },
        ),
        (
            Action::Enter {
                number: 0xC001,
                elements: vec![1],
                has_priorities: true,
            },
            Told::Enter(0xC001),
        ),
        (Action::Install(key.clone()), Told::Install(key)),
        (Action::Install(old_key.clone()), Told::Install(old_key)),
        (Action::Leave, Told::Leave),
    ];
    let mut joiner = Joiner::default();
    for (action, told) in actions {
        joiner.push(&wire::write_action(&action));
        assert_eq!(joiner.take_told(), Some(told));
    }
}

#[test]
fn a_restart_cuts_what_was_being_said() {
    let own = [2, 0x4D, 0x49, 0x4F, 0x53, 1];
    let hello = wire::write_report(&Report::Hello(own));
    let heard = Heard {
        channel: Channel {
            band: Band::Five,
            number: 36,
        },
        signal: -50,
        was_protected: false,
    };
    let frame = wire::write_report(&Report::Frame(vec![7; 200], heard));
    for cut in 0..frame.len() {
        let mut joiner = Joiner::default();
        joiner.push(&frame[..cut]);
        assert_eq!(joiner.take_hello(), None);
        // The greeting is also cut the first time.
        joiner.push(&hello[..cut % hello.len()]);
        joiner.push(&hello);
        assert_eq!(joiner.take_hello(), Some(own), "{cut}");
        // And what comes next is understood.
        joiner.push(&wire::write_report(&Report::Scanned));
        assert!(matches!(joiner.take_report(), Some(Report::Scanned)));
    }

    let send = wire::write_action(&Action::Send {
        frame: vec![7; 200],
        is_protected: true,
    });
    for cut in 0..send.len() {
        let mut joiner = Joiner::default();
        joiner.push(&send[..cut]);
        joiner.push(&wire::start());
        joiner.skip_to_start();
        assert_eq!(joiner.take_told(), Some(Told::Start), "{cut}");
    }
}
