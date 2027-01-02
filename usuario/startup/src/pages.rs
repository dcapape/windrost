//! The page files that the registry asks for.

/// What there is before anyone chooses: the system decides where and how large.
pub const AUTOMATIC: &str = r"?:\pagefile.sys";
/// The only drive where it can be.
const DRIVE: &str = "C:";

/// Its path and its two sizes in megabytes. With two zeros, the system chooses them.
#[derive(Debug, PartialEq)]
pub struct Wanted {
    pub path: String,
    pub smallest: i64,
    pub largest: i64,
}

/// One of the texts of the value: a path and, perhaps, two sizes.
pub fn parse(text: &str) -> Option<Wanted> {
    let mut path = text.trim();
    let mut sizes = [0; 2];
    if let Some((rest, largest)) = path.rsplit_once(' ')
        && let Some((rest, smallest)) = rest.trim_end().rsplit_once(' ')
        && let (Ok(smallest), Ok(largest)) = (smallest.parse(), largest.parse())
    {
        (path, sizes) = (rest.trim_end(), [smallest, largest]);
    }
    let path = path.trim_matches('"').replace("?:", DRIVE);
    let drive = path.get(..2)?;
    drive.eq_ignore_ascii_case(DRIVE).then_some(Wanted {
        path,
        smallest: sizes[0],
        largest: sizes[1],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(path: &str, smallest: i64, largest: i64) -> Option<Wanted> {
        let path = path.into();
        Some(Wanted {
            path,
            smallest,
            largest,
        })
    }

    #[test]
    fn what_windows_writes() {
        assert_eq!(parse(AUTOMATIC), wanted(r"C:\pagefile.sys", 0, 0));
        let sizes = parse(r"c:\pagefile.sys 512 2048");
        assert_eq!(sizes, wanted(r"c:\pagefile.sys", 512, 2048));
        assert_eq!(parse(r"C:\a b.sys 0 0"), wanted(r"C:\a b.sys", 0, 0));
        assert_eq!(parse(r"D:\pagefile.sys 16 16"), None);
        assert_eq!(parse(""), None);
    }
}
