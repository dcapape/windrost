//! Test of `msiexec.exe`: it makes some small `.msi` packages, installs them, updates them and
//! removes them. Only on windrost, because installing writes to the registry.

#[path = "../limited.rs"]
mod limited;
#[path = "../question.rs"]
mod question;

use msi::{Column, Insert, Package, PackageType, Value};
use ordenes::registry::{self, READ};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, io};

const FIRST: &str = "{11111111-2222-3333-4444-555555555501}";
const SECOND: &str = "{11111111-2222-3333-4444-555555555502}";
const FAMILY: &str = "{11111111-2222-3333-4444-5555555555FF}";
const FOLDER: &str = r"C:\Users\usuario\AppData\Local\Programs\Prueba de paquetes";
const KEY: &str = r"HKCU\Software\mi-os-paquetes";

/// Adds a table. In the columns, `*` means they are the key and `#`, that they are numbers. In the
/// rows, fields are separated by `|`, and an empty one has nothing.
fn table(package: &mut Package<File>, name: &str, columns: &str, rows: &[&str]) {
    let columns: Vec<&str> = columns.split(' ').collect();
    let build = |text: &&str| {
        let column = Column::build(text.trim_matches(['*', '#']));
        let column = match text.ends_with('*') {
            true => column.primary_key(),
            false => column.nullable(),
        };
        match text.starts_with('#') {
            true => column.int32(),
            false => column.string(255),
        }
    };
    if !package.has_table(name) {
        let list = columns.iter().map(build).collect();
        package.create_table(name, list).unwrap();
    }
    let value = |(column, text): (&&str, &str)| match text {
        "" => Value::Null,
        text if column.starts_with('#') => Value::Int(text.parse().unwrap()),
        text => Value::Str(text.replace('¦', "|")),
    };
    let rows = rows
        .iter()
        .map(|row| columns.iter().zip(row.split('|')).map(value).collect());
    let insert = Insert::into(name).rows(rows.collect());
    package.insert_rows(insert).unwrap();
}

fn cabinet(how: cab::CompressionType, files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = cab::CabinetBuilder::new();
    let folder = builder.add_folder(how);
    for (name, _) in files {
        folder.add_file(*name);
    }
    let mut writer = builder.build(io::Cursor::new(Vec::new())).unwrap();
    while let Some(mut file) = writer.next_file().unwrap() {
        let name = file.file_name().to_string();
        let found = files.iter().find(|(other, _)| *other == name);
        file.write_all(found.unwrap().1).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// Something that takes up several blocks and is not all the same.
fn large() -> Vec<u8> {
    (0..20_000_u32)
        .flat_map(|n| format!("{} ", n.wrapping_mul(2_654_435_761)).into_bytes())
        .collect()
}

fn create(folder: &Path, version: &str) -> PathBuf {
    let path = folder.join(format!("prueba-{version}.msi"));
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path);
    let mut package = Package::create(PackageType::Installer, file.unwrap()).unwrap();
    package.summary_info_mut().set_arch("x64");
    let p = &mut package;
    let product = if version == "1.0.0" { FIRST } else { SECOND };
    table(
        p,
        "Property",
        "Property* Value",
        &[
            &format!("ProductCode|{product}"),
            &format!("ProductVersion|{version}"),
            &format!("UpgradeCode|{FAMILY}"),
            "ProductName|Prueba",
            "ProductLanguage|1033",
            "Manufacturer|mi-os",
            "ALLUSERS|2",
            "MSIINSTALLPERUSER|1",
            r"INTERPRETE|C:\Windows\System32\cmd.exe",
        ],
    );
    table(
        p,
        "Directory",
        "Directory* Directory_Parent DefaultDir",
        &[
            "TARGETDIR||SourceDir",
            "ProgramFiles64Folder|TARGETDIR|PFiles",
            "APLICACION|ProgramFiles64Folder|PRUEBA~1¦Prueba de paquetes",
            "DATOS|APLICACION|datos:.",
            "ProgramMenuFolder|TARGETDIR|.",
        ],
    );
    table(
        p,
        "Component",
        "Component* ComponentId Directory_ #Attributes Condition KeyPath",
        &[
            "Uno||APLICACION|256||uno",
            "Dos||DATOS|256|NOT SIN_DATOS|dos",
            "Tres||APLICACION|256||tres",
        ],
    );
    table(
        p,
        "Feature",
        "Feature* Feature_Parent #Level",
        &["Principal||1", "Extra|Principal|3"],
    );
    table(
        p,
        "FeatureComponents",
        "Feature_* Component_*",
        &["Principal|Uno", "Principal|Dos", "Extra|Tres"],
    );
    table(
        p,
        "File",
        "File* Component_ FileName #FileSize #Attributes #Sequence",
        &[
            "uno|Uno|UNO~1.EXE¦programa de prueba.exe|100|0|1",
            "grande|Uno|grande.txt|100|0|2",
            "tres|Tres|tres.txt|3|0|3",
            "dos|Dos|dos.txt|3|0|4",
            "suelto|Dos|suelto.txt|6|0|5",
        ],
    );
    table(
        p,
        "Media",
        "#DiskId* #LastSequence Cabinet",
        &["1|3|#dentro.cab", "2|4|fuera.cab", "3|5|"],
    );
    table(
        p,
        "Registry",
        "Registry* #Root Key Name Value Component_",
        &[
            r#"r1|-1|Software\mi-os-paquetes|Texto|"[#uno]" "%1"|Uno"#,
            r"r2|-1|Software\mi-os-paquetes|Número|#-2|Uno",
            r"r3|-1|Software\mi-os-paquetes|Bytes|#x0aFf|Uno",
            r"r4|-1|Software\mi-os-paquetes|Varios|uno[~]dos|Uno",
            r"r5|-1|Software\mi-os-paquetes|Variable|#%%TEMP%|Uno",
            r"r6|-1|Software\mi-os-paquetes\vacía|+||Uno",
            r"r7|-1|Software\mi-os-paquetes|Vacío||Uno",
            r"r8|-1|Software\mi-os-paquetes|Extra|no|Tres",
        ],
    );
    table(
        p,
        "Shortcut",
        "Shortcut* Directory_ Name Component_ Target Arguments Description WkDir",
        &[
            "s1|ProgramMenuFolder|PRUEBA~1¦Prueba de paquetes|Uno|Principal|a b|Una prueba|APLICACION",
        ],
    );
    table(
        p,
        "Extension",
        "Extension* Component_* ProgId_ MIME_ Feature_",
        &["paquete-prueba|Uno|MiOs.Prueba|text/prueba|Principal"],
    );
    table(
        p,
        "ProgId",
        "ProgId* Description",
        &["MiOs.Prueba|Un documento"],
    );
    table(
        p,
        "Verb",
        "Extension_* Verb* Command Argument",
        &["paquete-prueba|open|&Abrir|\"%1\""],
    );
    if version == "4.0.0" {
        table(
            p,
            "ServiceInstall",
            "ServiceInstall* Name DisplayName #ServiceType #StartType #ErrorControl \
             LoadOrderGroup Dependencies StartName Password Arguments Component_ Description",
            &[
                "s1|mi-os-paquete|Servicio de [ProductName]|16|3|32769||RpcSs[~][~]|||\
                 own|Uno|Lo pone un paquete",
            ],
        );
        table(
            p,
            "ServiceControl",
            "ServiceControl* Name #Event Arguments #Wait Component_",
            &["c1|mi-os-paquete|163|a[~]b|1|Uno"],
        );
    }
    table(
        p,
        "Environment",
        "Environment* Name Value Component_",
        &["e1|=-RUTA_DE_PRUEBA|[~];[APLICACION]|Uno"],
    );
    table(
        p,
        "LaunchCondition",
        "Condition* Description",
        &["NOT PROHIBIDO|[ProductName] no quiere: [PROHIBIDO]."],
    );
    table(
        p,
        "Upgrade",
        "UpgradeCode* VersionMin* VersionMax #Attributes* ActionProperty",
        &[&format!("{FAMILY}|0.0.0|{version}|0|ANTERIOR")],
    );
    table(
        p,
        "CustomAction",
        "Action* #Type Source Target",
        &[
            "Poner|51|PUESTA|[ProductName]-[ANTERIOR]",
            r#"Copiar|50|INTERPRETE|/c echo [PUESTA]> "[APLICACION]accion.txt""#,
            "Biblioteca|1|Binaria|Funcion",
        ],
    );
    table(p, "Tipos", "Uno*", &["x"]);
    let mut steps = vec![
        "FindRelatedProducts||10".to_string(),
        "LaunchConditions||20".into(),
        "CostInitialize||30".into(),
        "CostFinalize||40".into(),
        "Poner||45".into(),
        "InstallValidate||50".into(),
        "RemoveExistingProducts||60".into(),
        "InstallFiles||70".into(),
        "RegisterProgIdInfo||71".into(),
        "RegisterExtensionInfo||72".into(),
        "CreateShortcuts||73".into(),
        "WriteRegistryValues||74".into(),
        "WriteEnvironmentStrings||75".into(),
        "Biblioteca|PUESTA = \"nunca\"|80".into(),
        "Copiar|NOT Installed AND PUESTA|81".into(),
        "InstallFinalize||90".into(),
    ];
    if version == "4.0.0" {
        steps.extend([
            "StopServices||65".to_string(),
            "InstallServices||83".into(),
            "StartServices||84".into(),
        ]);
    }
    if version == "3.0.0" {
        // The last one fails when everything is already in place, and it has to be undone.
        steps.push("Falla||85".into());
        table(
            p,
            "CustomAction",
            "Action* #Type Source Target",
            &["Falla|19||Falla a propósito"],
        );
    }
    let steps: Vec<_> = steps.iter().map(String::as_str).collect();
    table(
        p,
        "InstallExecuteSequence",
        "Action* Condition #Sequence",
        &steps,
    );

    // The service is this other program.
    let program = match version {
        "4.0.0" => r"C:\Pruebas\service_control.exe",
        _ => r"C:\Pruebas\hola.exe",
    };
    let program = fs::read(program).unwrap();
    let inside = cabinet(
        cab::CompressionType::MsZip,
        &[("uno", &program), ("grande", &large()), ("tres", b"no")],
    );
    let mut stream = package.write_stream("dentro.cab").unwrap();
    stream.write_all(&inside).unwrap();
    stream.flush().unwrap();
    drop(stream);
    package.flush().unwrap();
    let outside = cabinet(cab::CompressionType::None, &[("dos", b"dos")]);
    fs::write(folder.join("fuera.cab"), outside).unwrap();
    // What is loose is in the same folders it will have once installed.
    let loose = folder.join(r"PFiles\Prueba de paquetes");
    fs::create_dir_all(&loose).unwrap();
    fs::write(loose.join("suelto.txt"), "suelto").unwrap();
    path
}

fn run(arguments: &[&str]) -> i32 {
    let status = Command::new("msiexec").args(arguments).status().unwrap();
    status.code().unwrap()
}

fn files(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn key(path: &str) -> Option<registry::Key> {
    registry::Path::parse(path)?.open(READ).ok()
}

fn text(path: &str, name: &str) -> Option<String> {
    let value = key(path)?.value(name).ok()?;
    Some(registry::until_null(&registry::units(&value.data)))
}

fn describe(what: &str) {
    let folder = Path::new(FOLDER);
    println!(
        "{what}: {:?} {:?}",
        files(folder),
        files(&folder.join("datos"))
    );
    if let Some(key) = key(KEY) {
        for value in key.values().unwrap() {
            println!(
                "  {} {} {:x?}",
                value.name,
                value.kind,
                &value.data[..value.data.len().min(6)]
            );
        }
        println!("  claves {:?}", key.children());
    }
    println!("  texto {:?}", text(KEY, "Texto"));
    let classes = r"HKCU\Software\Classes";
    let command = text(&format!(r"{classes}\MiOs.Prueba\shell\open\command"), "");
    println!(
        "  tipo {:?} {command:?}",
        text(&format!(r"{classes}\.paquete-prueba"), "")
    );
    println!(
        "  variable {:?}",
        text(r"HKCU\Environment", "RUTA_DE_PRUEBA")
    );
    let menu = r"C:\Users\usuario\AppData\Roaming\Microsoft\Windows\Start Menu\Programs";
    let link = Path::new(menu).join("Prueba de paquetes.lnk");
    println!("  acceso directo {}", link.exists());
    for product in [FIRST, SECOND] {
        let path = format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{product}");
        let known = ["DisplayName", "DisplayVersion", "UninstallString"];
        println!("  apuntado {:?}", known.map(|name| text(&path, name)));
    }
}

/// As it is when the desktop opens it. What is for the user is installed without asking for
/// anything; what is for everyone asks for the rights of an administrator, and whoever runs this
/// answers.
fn as_the_user(package: &str) {
    const EVERYONE: &str = "MSIINSTALLPERUSER=";
    let folder = r"C:\Program Files\Prueba de paquetes";
    let list = || println!("  {:?}", files(Path::new(folder)));
    let questions = || println!("preguntas: {}", question::asked());
    println!("sin permiso: {}", run(&["/i", package, "/qn"]));
    describe("para el usuario");
    println!(
        "quitar sin permiso: {}",
        run(&[&format!("/X{FIRST}"), "/qn"])
    );
    describe("quitado sin permiso");
    questions();
    println!("que no: {}", run(&["/i", package, "/qn", EVERYONE]));
    list();
    println!("para todos: {}", run(&["/i", package, "/qn", EVERYONE]));
    list();
    let path = format!(r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\{FIRST}");
    println!("  apuntado {:?}", text(&path, "DisplayName"));
    println!("quitar lo de todos: {}", run(&["/x", package, "/qn"]));
    list();
    println!("  apuntado {:?}", text(&path, "DisplayName"));
    questions();
    println!("alguien más ha contestado: {}", question::is_broken());
}

fn main() {
    if !registry::has_authors() {
        println!("Esta prueba escribe en el registro, y solo se hace en windrost.");
        return;
    }
    let folder = env::temp_dir().join("paquetes");
    fs::create_dir_all(&folder).unwrap();
    let packages = ["1.0.0", "2.0.0", "3.0.0", "4.0.0"].map(|v| create(&folder, v));
    let [first, second, third, fourth] = packages.each_ref().map(|path| path.to_str().unwrap());

    match env::args().nth(1).as_deref() {
        Some("user") => {
            question::watch();
            return as_the_user(first);
        }
        Some(_) => std::process::exit(limited::run_as_user() as i32),
        None => {}
    }

    println!("sin paquete: {}", run(&["/i", "no-esta.msi", "/qn"]));
    println!("mal escrita: {}", run(&["/x", "{no-esta}", "/qn"]));
    println!(
        "no quiere: {}",
        run(&["/i", first, "/qn", "PROHIBIDO=por esto"])
    );
    println!("instalar: {}", run(&["/i", first, "/quiet", "/norestart"]));
    describe("primera");
    let program = Path::new(FOLDER).join("programa de prueba.exe");
    println!(
        "funciona: {:?}",
        Command::new(&program).output().map(|o| o.status.code())
    );
    let copied = fs::read(Path::new(FOLDER).join("grande.txt")).unwrap_or_default();
    println!("igual: {}", copied == large());
    let log = folder.join("log.txt");
    let log = log.to_str().unwrap();
    println!(
        "actualizar: {}",
        run(&[
            "/l*v",
            log,
            "/i",
            second,
            "/qn",
            "ADDLOCAL=ALL",
            "SIN_DATOS=1"
        ])
    );
    describe("segunda");
    let action = fs::read_to_string(Path::new(FOLDER).join("accion.txt"));
    println!("acción: {:?}", action.unwrap_or_default().trim());
    let lines = fs::read_to_string(log).unwrap_or_default();
    println!("diario: {}", lines.contains("Se quita Prueba 1.0.0"));
    // It is not from the package, and would remain.
    let _ = fs::remove_file(Path::new(FOLDER).join("accion.txt"));
    println!("quitar: {}", run(&[&format!("/X{SECOND}"), "/qn"]));
    describe("quitado");
    println!("queda la carpeta: {}", Path::new(FOLDER).exists());
    println!("falla: {}", run(&["/i", third, "/qn"]));
    describe("deshecho");
    println!(
        "otra carpeta: {}",
        run(&["/i", first, "/qn", r"APLICACION=C:\Otra"])
    );
    println!("  {:?}", files(Path::new(r"C:\Otra")));
    println!("quitar con el paquete: {}", run(&["/x", first, "/qn"]));
    println!("  {:?}", files(Path::new(r"C:\Otra")));
    with_service(fourth);
}

/// One that brings a service, which it leaves running and stops when it is removed.
fn with_service(package: &str) {
    let look = || {
        let output = Command::new("sc").args(["query", "mi-os-paquete"]).output();
        let output = output.unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let state = text.lines().find(|line| line.contains("STATE"));
        println!(
            "  servicio {:?} {:?}",
            output.status.code(),
            state.map(str::trim)
        );
    };
    println!("con servicio: {}", run(&["/i", package, "/qn"]));
    look();
    println!(
        "  {:?} {:?}",
        text(
            r"HKLM\SYSTEM\CurrentControlSet\Services\mi-os-paquete",
            "DisplayName"
        ),
        text(
            r"HKLM\SYSTEM\CurrentControlSet\Services\mi-os-paquete",
            "Description"
        )
    );
    println!("encima: {}", run(&["/i", package, "/qn", "REINSTALL=ALL"]));
    look();
    println!("quitar el del servicio: {}", run(&["/x", package, "/qn"]));
    look();
    let program = Path::new(FOLDER).join("programa de prueba.exe");
    println!("  queda su programa: {}", program.exists());
}
