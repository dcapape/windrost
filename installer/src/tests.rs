//! The database as a whole: what is saved can be read, and the queries, the changes and the transforms
//! do what the documentation of Windows says.

use crate::database::{Cell, Database, Form, Source};
use crate::view::{Change, Record, View};
use crate::{Answer, archive, error, transform, validate};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// An empty folder, which goes away with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Relaxed);
        let name = format!("installer-{}-{count}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(database: &mut Database, text: &str) -> Answer {
    View::open(database, text)?.execute(database, &Record::default())
}

fn run_with(database: &mut Database, text: &str, given: &[Cell]) -> Answer {
    View::open(database, text)?.execute(database, &Record::of(given.iter().cloned()))
}

fn query(database: &mut Database, text: &str) -> Vec<String> {
    let mut view = View::open(database, text).unwrap();
    view.execute(database, &Record::default()).unwrap();
    let mut lines = Vec::new();
    while let Ok(record) = view.fetch() {
        let cells: Vec<String> = record.values().iter().map(Cell::show).collect();
        lines.push(cells.join("|"));
    }
    lines
}

fn sorted(database: &mut Database, text: &str) -> Vec<String> {
    let mut lines = query(database, text);
    lines.sort();
    lines
}

const FILES: &str = "CREATE TABLE `File` (`File` CHAR(72) NOT NULL, `Name` CHAR(255) NOT NULL \
    LOCALIZABLE, `Size` LONG NOT NULL, `Order` SHORT PRIMARY KEY `File`)";
const DATA: &str = "CREATE TABLE `Binary` (`Name` CHAR(72) NOT NULL, `Data` OBJECT NOT NULL \
    PRIMARY KEY `Name`)";

fn sample(path: &Path) -> Database {
    let mut database = Database::new(path, Form::Installer);
    for text in [
        FILES,
        DATA,
        "CREATE TABLE `Property` (`Property` CHAR(72) NOT NULL, `Value` LONGCHAR NOT NULL \
         LOCALIZABLE PRIMARY KEY `Property`)",
        "INSERT INTO `File` (`File`, `Name`, `Size`, `Order`) VALUES ('a', 'uno.txt', 70000, 3)",
        "INSERT INTO `File` (`File`, `Name`, `Size`, `Order`) VALUES ('b', 'dos.txt', -5, 1)",
        "INSERT INTO `File` (`File`, `Name`, `Size`) VALUES ('c', 'añadido.txt', 0)",
        "INSERT INTO `Property` (`Property`, `Value`) VALUES ('ProductCode', '{A}')",
        "INSERT INTO `Property` (`Property`, `Value`) VALUES ('ProductVersion', '1.2.3')",
    ] {
        run(&mut database, text).expect(text);
    }
    let data = Cell::Stream(Source::new(vec![7; 9000]));
    let insert = "INSERT INTO `Binary` (`Name`, `Data`) VALUES ('icon', ?)";
    run_with(&mut database, insert, &[data]).unwrap();
    database
}

fn in_memory() -> Database {
    sample(Path::new(""))
}

#[test]
fn save_and_open() {
    let folder = Folder::new();
    let path = folder.file("a.msi");
    sample(&path).save().unwrap();
    let mut database = Database::open(&path).unwrap();
    let all = "SELECT * FROM `File` ORDER BY `Order`";
    let lines = ["c|añadido.txt|0|", "b|dos.txt|-5|1", "a|uno.txt|70000|3"];
    assert_eq!(query(&mut database, all), lines);
    // Saving over the file from which the streams are read.
    run(&mut database, "DELETE FROM `File` WHERE `File` = 'b'").unwrap();
    database.save().unwrap();
    let data = database.stream("Binary.icon").unwrap();
    assert_eq!(data.read().unwrap(), vec![7; 9000]);
    let mut database = Database::open(&path).unwrap();
    assert_eq!(query(&mut database, all), [lines[0], lines[2]]);
    let data = database.stream("Binary.icon").unwrap();
    assert_eq!(data.read().unwrap(), vec![7; 9000]);
}

#[test]
fn queries() {
    let mut database = in_memory();
    for (text, expected) in [
        (
            "SELECT `Name` FROM `File` WHERE `Size` > 0",
            vec!["uno.txt"],
        ),
        ("SELECT `File` FROM `File` WHERE `Order` IS NULL", vec!["c"]),
        (
            "SELECT `File` FROM `File` WHERE `Order` IS NOT NULL",
            vec!["a", "b"],
        ),
        (
            "SELECT `File` FROM `File` WHERE `File`='a' OR `Size`=-5 AND `Order`=1",
            vec!["a", "b"],
        ),
        (
            "SELECT `File`.`File`, `Property`.`Value` FROM `File`, `Property` WHERE \
             `Property`.`Property`='ProductCode' AND `File`.`Order` < 2",
            vec!["b|{A}"],
        ),
        (
            "SELECT `Name` FROM `_Tables`",
            vec!["Binary", "File", "Property"],
        ),
        (
            "SELECT `Name` FROM `_Columns` WHERE `Table`='Binary'",
            vec!["Data", "Name"],
        ),
    ] {
        assert_eq!(sorted(&mut database, text), expected, "{text}");
    }
    for wrong in [
        "SELECT * FROM `Nothing`",
        "SELECT `Nothing` FROM `File`",
        "SELECT FROM `File`",
        "INSERT INTO `File` (`File`) VALUES ('a', 'b')",
        "UPDATE `File` SET `File`='z'",
        "CREATE TABLE `File` (`A` SHORT NOT NULL PRIMARY KEY `A`)",
        "",
    ] {
        let result = run(&mut database, wrong);
        assert_eq!(result, Err(error::BAD_QUERY_SYNTAX), "{wrong}");
    }
    let again = "INSERT INTO `File` (`File`, `Name`, `Size`) VALUES ('a', 'x', 1)";
    assert_eq!(run(&mut database, again), Err(error::FUNCTION_FAILED));
    run(
        &mut database,
        "UPDATE `File` SET `Size`=9, `Order`=4 WHERE `File`='c'",
    )
    .unwrap();
    let row = query(
        &mut database,
        "SELECT `Size`, `Order` FROM `File` WHERE `File`='c'",
    );
    assert_eq!(row, ["9|4"]);
    run(&mut database, "ALTER TABLE `File` ADD `More` CHAR(9)").unwrap();
    assert_eq!(query(&mut database, "SELECT `More` FROM `File`").len(), 3);
    run(&mut database, "DROP TABLE `File`").unwrap();
    assert!(run(&mut database, "SELECT * FROM `File`").is_err());
}

#[test]
fn many_rows() {
    // Joining by a key has to look it up, not go through everything.
    let mut database = Database::new(Path::new(""), Form::Installer);
    for name in ["A", "B"] {
        let text = format!("CREATE TABLE `{name}` (`K` LONG NOT NULL PRIMARY KEY `K`)");
        run(&mut database, &text).unwrap();
        for number in 0..20_000 {
            database.insert(name, &[Cell::Int(number)], false).unwrap();
        }
    }
    let text = "SELECT `A`.`K` FROM `A`, `B` WHERE `A`.`K` = `B`.`K`";
    assert_eq!(query(&mut database, text).len(), 20_000);
}

#[test]
fn modify() {
    let mut database = in_memory();
    let mut view = View::open(&database, "SELECT `File`, `Name`, `Size` FROM `File`").unwrap();
    view.execute(&mut database, &Record::default()).unwrap();
    let mut record = view.fetch().unwrap();
    record.cells[2] = Cell::text("otro.txt");
    view.modify(&mut database, Change::Update, &mut record)
        .unwrap();
    let text = "SELECT `Name`, `Order` FROM `File` WHERE `File`='a'";
    // What the view does not have is not lost.
    assert_eq!(query(&mut database, text), ["otro.txt|3"]);
    record.cells[1] = Cell::text("z");
    let changed = view.modify(&mut database, Change::Update, &mut record);
    assert_eq!(changed, Err(error::FUNCTION_FAILED));
    view.modify(&mut database, Change::Replace, &mut record)
        .unwrap();
    assert!(query(&mut database, text).is_empty());
    view.modify(&mut database, Change::Delete, &mut record)
        .unwrap();
    assert_eq!(query(&mut database, "SELECT `File` FROM `File`").len(), 2);
    let mut new = Record::of([Cell::text("n"), Cell::text("n.txt"), Cell::Int(1)]);
    view.modify(&mut database, Change::Insert, &mut new)
        .unwrap();
    assert!(
        view.modify(&mut database, Change::Insert, &mut new)
            .is_err()
    );
    view.modify(&mut database, Change::Merge, &mut new).unwrap();
    let mut seek = Record::of([Cell::text("b"), Cell::Null, Cell::Null]);
    view.modify(&mut database, Change::Seek, &mut seek).unwrap();
    assert_eq!(seek.get(3), &Cell::Int(-5));
}

#[test]
fn temporary_rows() {
    let folder = Folder::new();
    let path = folder.file("a.msi");
    let mut database = sample(&path);
    let text = "INSERT INTO `File` (`File`, `Name`, `Size`) VALUES ('t', 't', 1) TEMPORARY";
    run(&mut database, text).unwrap();
    assert_eq!(query(&mut database, "SELECT `File` FROM `File`").len(), 4);
    database.save().unwrap();
    let mut database = Database::open(&path).unwrap();
    assert_eq!(query(&mut database, "SELECT `File` FROM `File`").len(), 3);
}

#[test]
fn text_archives() {
    const NAMES: [&str; 4] = ["File", "Binary", "Property", "_SummaryInformation"];
    let folder = Folder::new();
    let mut database = in_memory();
    let text = "INSERT INTO `Property` (`Property`, `Value`) VALUES ('Lines', ?)";
    run_with(&mut database, text, &[Cell::text("uno\r\ndos\ttres")]).unwrap();
    let file = |name: &str| PathBuf::from(format!("{name}.idt"));
    for name in NAMES {
        archive::export(&database, name, &folder.0, &file(name)).unwrap();
    }
    let written = fs::read(folder.file("File.idt")).unwrap();
    let start = b"File\tName\tSize\tOrder\r\ns72\tl255\ti4\tI2\r\n1252\tFile\tFile\r\n";
    assert!(
        written.starts_with(start),
        "{}",
        String::from_utf8_lossy(&written)
    );
    let mut other = Database::new(Path::new(""), Form::Installer);
    for name in NAMES {
        archive::import(&mut other, &folder.0, &file(name)).unwrap();
    }
    for name in ["File", "Property"] {
        let text = format!("SELECT * FROM `{name}`");
        assert_eq!(sorted(&mut database, &text), sorted(&mut other, &text));
    }
    assert_eq!(database.summary, other.summary);
    assert_eq!(other.stream("Binary.icon").unwrap().len(), 9000);
}

#[test]
fn merging() {
    let (mut database, mut other) = (in_memory(), in_memory());
    run(
        &mut other,
        "INSERT INTO `File` (`File`, `Name`, `Size`) VALUES ('d', 'd', 1)",
    )
    .unwrap();
    archive::merge(&mut database, &other, "Notes").unwrap();
    assert_eq!(query(&mut database, "SELECT `File` FROM `File`").len(), 4);
    assert!(!database.tables.contains_key("Notes"));
    run(&mut other, "UPDATE `File` SET `Size`=1").unwrap();
    assert!(archive::merge(&mut database, &other, "Notes").is_err());
    assert_eq!(query(&mut database, "SELECT * FROM `Notes`"), ["File|3"]);
}

#[test]
fn transforms() {
    use transform::check::{EQUAL, MAJOR, PRODUCT};
    let folder = Folder::new();
    let (old, mut new) = (in_memory(), in_memory());
    for text in [
        "DELETE FROM `File` WHERE `File`='b'",
        "UPDATE `File` SET `Size`=12345678, `Order`=NULL WHERE `File`='a'",
        "INSERT INTO `File` (`File`, `Name`, `Size`, `Order`) VALUES ('ñ', 'eñe', -1, -2)",
        "UPDATE `Property` SET `Value`='2.0.0' WHERE `Property`='ProductVersion'",
        "ALTER TABLE `File` ADD `More` CHAR(9)",
        "UPDATE `File` SET `More`='x' WHERE `File`='c'",
        "CREATE TABLE `New` (`A` SHORT NOT NULL, `B` CHAR(5) PRIMARY KEY `A`)",
        "INSERT INTO `New` (`A`, `B`) VALUES (1, 'b')",
    ] {
        run(&mut new, text).expect(text);
    }
    let change = "UPDATE `Binary` SET `Data`=? WHERE `Name`='icon'";
    run_with(
        &mut new,
        change,
        &[Cell::Stream(Source::new(vec![1, 2, 3]))],
    )
    .unwrap();
    assert!(transform::generate(&old, &old).is_none());
    let storage = transform::generate(&new, &old).unwrap();
    let summary = transform::describe(&new, &old, 0, PRODUCT | MAJOR | EQUAL);
    let path = folder.file("a.mst");
    transform::file(&path, &storage, summary).save().unwrap();

    let (summary, storage) = transform::open(&path).unwrap();
    let mut changed = old.clone();
    assert!(transform::is_for(&changed, &summary));
    transform::apply(&mut changed, &storage, 0).unwrap();
    for name in ["File", "Property", "New"] {
        let text = format!("SELECT * FROM `{name}`");
        assert_eq!(sorted(&mut changed, &text), sorted(&mut new, &text));
    }
    let data = changed.stream("Binary.icon").unwrap();
    assert_eq!(data.read().unwrap(), [1, 2, 3]);
    assert!(!transform::is_for(&changed, &summary));
    // Again, there is nothing left to delete, and none of it is done.
    assert!(transform::apply(&mut changed, &storage, 0).is_err());
    transform::apply(&mut changed, &storage, transform::forgive::ALL).unwrap();
    let mut seen = old.clone();
    transform::apply(&mut seen, &storage, transform::forgive::VIEW).unwrap();
    let text = "SELECT `Row` FROM `_TransformView` WHERE `Table`='File' AND `Column`='DELETE'";
    assert_eq!(query(&mut seen, text), ["b"]);
}

#[test]
fn validation() {
    use validate::Fault::{BadLink, DuplicateKey, Overflow};
    let mut database = in_memory();
    for text in [
        "CREATE TABLE `_Validation` (`Table` CHAR(32) NOT NULL, `Column` CHAR(32) NOT NULL, \
         `Nullable` CHAR(4) NOT NULL, `MinValue` LONG, `MaxValue` LONG, `KeyTable` CHAR(255), \
         `KeyColumn` SHORT, `Category` CHAR(32), `Set` CHAR(255), `Description` CHAR(255) \
         PRIMARY KEY `Table`, `Column`)",
        "INSERT INTO `_Validation` (`Table`,`Column`,`Nullable`,`MinValue`,`MaxValue`) \
         VALUES ('File','Size','N',0,100)",
        "INSERT INTO `_Validation` (`Table`,`Column`,`Nullable`,`KeyTable`,`KeyColumn`) \
         VALUES ('File','File','N','Property',1)",
    ] {
        run(&mut database, text).expect(text);
    }
    let text = "SELECT `File`, `Size` FROM `File` WHERE `File`='a'";
    let mut view = View::open(&database, text).unwrap();
    view.execute(&mut database, &Record::default()).unwrap();
    let mut record = view.fetch().unwrap();
    let result = view.modify(&mut database, Change::Validate, &mut record);
    assert_eq!(result, Err(error::INVALID_DATA));
    let faults: Vec<_> = view.problems.iter().map(|one| one.fault).collect();
    assert_eq!(faults, [BadLink, Overflow]);
    let _ = view.modify(&mut database, Change::ValidateNew, &mut record);
    assert_eq!(view.problems[0].fault, DuplicateKey);
}

#[test]
fn held_tables() {
    let mut database = in_memory();
    let text = "CREATE TABLE `T` (`A` SHORT NOT NULL TEMPORARY PRIMARY KEY `A`) HOLD";
    run(&mut database, text).unwrap();
    run(&mut database, "ALTER TABLE `T` HOLD").unwrap();
    run(&mut database, "ALTER TABLE `T` FREE").unwrap();
    assert!(database.tables.contains_key("T"));
    run(&mut database, "ALTER TABLE `T` FREE").unwrap();
    assert!(!database.tables.contains_key("T"));
}

#[test]
fn patterns() {
    let chars = |text: &str| -> Vec<char> { text.chars().collect() };
    for (pattern, name, expected) in [
        ("*", "a.txt", true),
        ("*.log", "a.log", true),
        ("*.log", "a.log.1", false),
        ("a?c.*", "abc.d", true),
        ("abc", "abcd", false),
    ] {
        let found = crate::package::matches(&chars(pattern), &chars(name));
        assert_eq!(found, expected, "{pattern}");
    }
}

/// As the programs that make patches put the transforms in them.
#[test]
fn storages_are_put_in_with_queries() {
    let folder = Folder::new();
    let mut old = sample(&folder.file("old.msi"));
    old.save().unwrap();
    let mut new = old.clone();
    let change = "UPDATE `Property` SET `Value`='9.9.9' WHERE `Property`='ProductVersion'";
    run(&mut new, change).unwrap();
    let storage = transform::generate(&new, &old).unwrap();
    let path = folder.file("one.mst");
    let mut file = transform::file(&path, &storage, transform::describe(&new, &old, 0, 0));
    file.save().unwrap();
    let data = Cell::Stream(Source::new(fs::read(&path).unwrap()));

    let path = folder.file("one.msp");
    let mut patch = Database::new(&path, Form::Patch);
    let text = "INSERT INTO `_Storages` (`Name`, `Data`) VALUES ('#T1', ?)";
    run_with(&mut patch, text, &[data]).unwrap();
    patch.save().unwrap();

    let patch = Database::open(&path).unwrap();
    assert!(patch.storages["#T1"].summary().is_some());
    transform::apply(&mut old, &patch.storages["#T1"], 0).unwrap();
    assert_eq!(transform::property(&old, "ProductVersion"), "9.9.9");
}
