//! The list of countries, which is in a text file that `cargo xtask` extracts from the Windows
//! where windrost is prepared: a line for each one, with what can be asked about it separated by tabs,
//! from the latitude to the number (`GEO_LATITUDE` to `GEO_ID`).

/// Where it is installed.
pub const FILE: &str = r"C:\Windows\System32\paises.txt";

/// How many things can be asked about each one.
pub const KINDS: usize = 17;

pub fn entries(text: &str) -> impl Iterator<Item = [&str; KINDS]> {
    text.lines().filter_map(|line| {
        let mut all = [""; KINDS];
        let mut fields = line.split('\t');
        for field in &mut all {
            *field = fields.next()?;
        }
        Some(all)
    })
}
