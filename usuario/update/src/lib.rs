//! What Windrost Update knows and decides: which apps have a new version, what has to be done next
//! and what the service and its window say to each other. Nothing here touches the system.

/// Where the service listens. Only the system can create one there, and any program that has not been
/// confined can ask it things.
pub const PIPE: &str = r"\\.\pipe\protectedprefix\mi-os\windrost-update";
/// The longest message.
pub const LONGEST: usize = 256 * 1024;

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
/// How often it looks for new versions.
const EVERY: u64 = 12 * HOUR;
/// What it waits after each failed search. The network may take a while when the computer starts.
const RETRIES: [u64; 4] = [60, 5 * 60, 15 * 60, HOUR];
/// What it waits for an app to be closed.
const WHILE_OPEN: u64 = 10 * 60;
pub const PAUSE: u64 = 7 * DAY;
const LONGEST_HISTORY: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Pending,
    /// Someone has asked for it.
    Queued,
    /// With what has been downloaded, out of a hundred.
    Installing(u32),
    /// It cannot be changed while it is open.
    Open,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub id: String,
    pub from: String,
    pub to: String,
    /// Zero if it is not known.
    pub size: u64,
    pub date: String,
    pub status: Status,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub time: u64,
    pub id: String,
    pub from: String,
    pub to: String,
    /// Why it could not be installed.
    pub error: Option<String>,
}

/// The times are seconds since 1970.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub is_searching: bool,
    pub pending: Vec<Update>,
    /// Apps with a problem, and which one.
    pub notices: Vec<(String, String)>,
    /// The most recent goes first.
    pub history: Vec<Entry>,
    /// The last search that went well.
    pub last_search: u64,
    /// Why the last one went wrong.
    pub error: Option<String>,
    /// Whether it installs without being asked.
    pub is_automatic: bool,
    pub paused_until: u64,
    wants_search: bool,
    failures: usize,
    /// When it searches again after a failure, or tries again with the apps that were open.
    next_search: u64,
    next_open: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Status,
    Search,
    /// These, or all if there are none.
    Install(Vec<String>),
    Automatic(bool),
    Pause(bool),
}

#[derive(Debug, PartialEq)]
pub enum Job {
    Search,
    Install(String),
    Nothing,
}

/// How an installation has ended.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// With the version installed, which may be more recent than the one found, or without one if it
    /// was already up to date.
    Installed(Option<String>),
    Open,
    Failed(String),
}

/// What a search has found.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub pending: Vec<Update>,
    pub notices: Vec<(String, String)>,
}

/// So that it fits in a field.
fn clean(text: &str) -> String {
    text.replace(['\t', '\r', '\n'], " ")
}

fn flag(is_on: bool) -> u8 {
    is_on.into()
}

impl Request {
    pub fn write(&self) -> String {
        match self {
            Self::Status => "status".into(),
            Self::Search => "search".into(),
            Self::Install(ids) => {
                let ids = ids.iter().map(|id| format!("\t{}", clean(id)));
                format!("install{}", ids.collect::<String>())
            }
            Self::Automatic(is_on) => format!("automatic\t{}", flag(*is_on)),
            Self::Pause(is_on) => format!("pause\t{}", flag(*is_on)),
        }
    }

    /// Any program can look for updates and install them, as in Windows. What leaves the apps without
    /// them is only for administrators.
    pub fn needs_administrator(&self) -> bool {
        matches!(self, Self::Automatic(false) | Self::Pause(true))
    }

    pub fn read(text: &str) -> Option<Self> {
        let fields: Vec<&str> = text.split('\t').collect();
        Some(match fields[..] {
            ["status"] => Self::Status,
            ["search"] => Self::Search,
            ["install", ref ids @ ..] => {
                Self::Install(ids.iter().map(|&id| id.to_owned()).collect())
            }
            ["automatic", is_on] => Self::Automatic(is_on == "1"),
            ["pause", is_on] => Self::Pause(is_on == "1"),
            _ => return None,
        })
    }
}

impl Report {
    /// From what `gestor pending` writes.
    pub fn read(text: &str) -> Self {
        let mut report = Self::default();
        for line in text.lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["+", id, from, to, size, date] => report.pending.push(Update {
                    id: id.into(),
                    from: from.into(),
                    to: to.into(),
                    size: size.parse().unwrap_or(0),
                    date: date.into(),
                    status: Status::Pending,
                }),
                ["!", id, ref text @ ..] => report.notices.push((id.into(), text.join(" "))),
                _ => {}
            }
        }
        report
    }
}

/// The last percentage in what `gestor` has written so far.
pub fn percentage(output: &str) -> Option<u32> {
    let mut words = output.rsplit([' ', '\r', '\n']);
    words.find_map(|word| {
        word.strip_suffix('%')?
            .parse()
            .ok()
            .filter(|&all| all <= 100)
    })
}

/// The version that `gestor` says it is downloading.
pub fn downloaded(output: &str, id: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let (version, _) = line.strip_prefix(id)?.strip_prefix(' ')?.split_once(": ")?;
        Some(version.to_owned())
    })
}

/// Why `gestor` has failed.
pub fn failure(output: &str) -> Option<String> {
    let mut lines = output.lines().rev();
    lines.find_map(|line| Some(line.trim().strip_prefix("Error: ")?.to_owned()))
}

impl State {
    /// As it is told to the window and kept on the disk.
    pub fn write(&self) -> String {
        let mut lines = vec![
            format!("searching\t{}", flag(self.is_searching)),
            format!("last\t{}", self.last_search),
            format!("automatic\t{}", flag(self.is_automatic)),
            format!("paused\t{}", self.paused_until),
        ];
        if let Some(error) = &self.error {
            lines.push(format!("error\t{}", clean(error)));
        }
        for one in &self.pending {
            let (status, detail) = match &one.status {
                Status::Pending => ("pending", String::new()),
                Status::Queued => ("queued", String::new()),
                Status::Installing(done) => ("installing", done.to_string()),
                Status::Open => ("open", String::new()),
                Status::Failed(why) => ("failed", clean(why)),
            };
            let Update { id, from, to, .. } = one;
            let (size, date) = (one.size, &one.date);
            lines.push(format!(
                "update\t{id}\t{from}\t{to}\t{size}\t{date}\t{status}\t{detail}"
            ));
        }
        for (id, text) in &self.notices {
            lines.push(format!("notice\t{id}\t{}", clean(text)));
        }
        for one in &self.history {
            let Entry {
                time,
                id,
                from,
                to,
                error,
            } = one;
            let error = clean(error.as_deref().unwrap_or_default());
            lines.push(format!("history\t{time}\t{id}\t{from}\t{to}\t{error}"));
        }
        lines.join("\n")
    }

    /// What is not understood is left as at the start.
    pub fn read(text: &str) -> Self {
        let mut state = Self::default();
        for line in text.lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["searching", is_on] => state.is_searching = is_on == "1",
                ["last", time] => state.last_search = time.parse().unwrap_or(0),
                ["automatic", is_on] => state.is_automatic = is_on == "1",
                ["paused", time] => state.paused_until = time.parse().unwrap_or(0),
                ["error", text] => state.error = Some(text.into()),
                ["update", id, from, to, size, date, status, detail] => {
                    state.pending.push(Update {
                        id: id.into(),
                        from: from.into(),
                        to: to.into(),
                        size: size.parse().unwrap_or(0),
                        date: date.into(),
                        status: match status {
                            "queued" => Status::Queued,
                            "installing" => Status::Installing(detail.parse().unwrap_or(0)),
                            "open" => Status::Open,
                            "failed" => Status::Failed(detail.into()),
                            _ => Status::Pending,
                        },
                    });
                }
                ["notice", id, text] => state.notices.push((id.into(), text.into())),
                ["history", time, id, from, to, error] => state.history.push(Entry {
                    time: time.parse().unwrap_or(0),
                    id: id.into(),
                    from: from.into(),
                    to: to.into(),
                    error: (!error.is_empty()).then(|| error.into()),
                }),
                _ => {}
            }
        }
        state
    }

    /// The service has just opened: whatever was being done has been cut short.
    pub fn restart(&mut self) {
        self.is_searching = false;
        for one in &mut self.pending {
            if matches!(one.status, Status::Queued | Status::Installing(_)) {
                one.status = Status::Pending;
            }
        }
    }

    /// The clock may have been set back.
    pub fn is_paused(&self, now: u64) -> bool {
        now < self.paused_until && self.paused_until - now <= PAUSE
    }

    /// What is being installed and how much has been downloaded.
    pub fn installing(&self) -> Option<(&str, u32)> {
        self.pending.iter().find_map(|one| match one.status {
            Status::Installing(done) => Some((&one.id[..], done)),
            _ => None,
        })
    }

    pub fn ask(&mut self, request: Request, now: u64) {
        match request {
            Request::Status => {}
            Request::Search => self.wants_search = !self.is_searching,
            Request::Install(ids) => {
                for one in &mut self.pending {
                    let is_wanted = ids.is_empty() || ids.contains(&one.id);
                    if is_wanted && !matches!(one.status, Status::Installing(_)) {
                        one.status = Status::Queued;
                    }
                }
            }
            Request::Automatic(is_on) => self.is_automatic = is_on,
            Request::Pause(true) => self.paused_until = now + PAUSE,
            Request::Pause(false) => self.paused_until = 0,
        }
    }

    /// Whether it is time to search. If the clock has been set back, it is.
    fn is_search_due(&self, now: u64) -> bool {
        if self.failures > 0 {
            let longest = RETRIES[RETRIES.len() - 1];
            return now >= self.next_search || self.next_search - now > longest;
        }
        now >= self.last_search + EVERY || now < self.last_search
    }

    /// What has to be done now, which counts as started.
    pub fn next_job(&mut self, now: u64) -> Job {
        let can_choose = !self.is_paused(now);
        let queued = self
            .pending
            .iter()
            .position(|one| one.status == Status::Queued);
        if queued.is_none() && (self.wants_search || can_choose && self.is_search_due(now)) {
            (self.wants_search, self.is_searching) = (false, true);
            return Job::Search;
        }
        let may_retry = now >= self.next_open || self.next_open - now > WHILE_OPEN;
        let automatic = || {
            self.pending.iter().position(|one| match one.status {
                Status::Pending => true,
                Status::Open => may_retry,
                _ => false,
            })
        };
        let chosen = match queued {
            None if can_choose && self.is_automatic => automatic(),
            queued => queued,
        };
        let Some(one) = chosen.map(|at| &mut self.pending[at]) else {
            return Job::Nothing;
        };
        one.status = Status::Installing(0);
        Job::Install(one.id.clone())
    }

    pub fn found(&mut self, result: Result<Report, String>, now: u64) {
        self.is_searching = false;
        match result {
            Ok(mut report) => {
                // Someone may have asked for one in the meantime.
                for one in &mut report.pending {
                    let is_queued =
                        |old: &&Update| old.id == one.id && old.status == Status::Queued;
                    if self.pending.iter().any(|old| is_queued(&old)) {
                        one.status = Status::Queued;
                    }
                }
                (self.pending, self.notices) = (report.pending, report.notices);
                (self.error, self.failures, self.last_search) = (None, 0, now);
            }
            Err(error) => {
                let pause = RETRIES[self.failures.min(RETRIES.len() - 1)];
                self.error = Some(error);
                self.failures += 1;
                self.next_search = now + pause;
            }
        }
    }

    /// How much has been downloaded.
    pub fn advance(&mut self, id: &str, percentage: u32) {
        if let Some(one) = self.pending.iter_mut().find(|one| one.id == id) {
            one.status = Status::Installing(percentage);
        }
    }

    pub fn finish(&mut self, id: &str, outcome: Outcome, now: u64) {
        let Some(at) = self.pending.iter().position(|one| one.id == id) else {
            return;
        };
        let (from, to) = (self.pending[at].from.clone(), self.pending[at].to.clone());
        let note = |to, error| {
            let id = id.to_owned();
            let time = now;
            self.history.insert(
                0,
                Entry {
                    time,
                    id,
                    from,
                    to,
                    error,
                },
            );
            self.history.truncate(LONGEST_HISTORY);
        };
        match outcome {
            Outcome::Installed(version) => {
                if let Some(version) = version {
                    note(version, None);
                }
                self.pending.remove(at);
            }
            Outcome::Open => {
                self.pending[at].status = Status::Open;
                self.next_open = now + WHILE_OPEN;
            }
            Outcome::Failed(why) => {
                note(to, Some(why.clone()));
                self.pending[at].status = Status::Failed(why);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;
    const FOUND: &str = "=\tmask\t0.11.7\r\n+\tzet\tv0.1\tv2.1.0\t714044\t2026-11-17\r\n\
        +\trip2\tv0.1\tv0.9.7\t0\t\r\n!\tdiskus\tRustyard la ha retirado\r\n";

    #[test]
    fn who_can_ask() {
        use Request::*;
        for free in [
            Status,
            Search,
            Install(vec![]),
            Automatic(true),
            Pause(false),
        ] {
            assert!(!free.needs_administrator(), "{free:?}");
        }
        for one in [Automatic(false), Pause(true)] {
            assert!(one.needs_administrator(), "{one:?}");
            // As the window passes it to the program that it opens.
            assert_eq!(Request::read(&one.write()), Some(one));
        }
    }

    fn with_two() -> State {
        let mut state = State::default();
        assert_eq!(state.next_job(NOW), Job::Search);
        state.found(Ok(Report::read(FOUND)), NOW);
        state
    }

    fn install(id: &str) -> Job {
        Job::Install(id.into())
    }

    #[test]
    fn what_is_found_waits_to_be_asked_for() {
        let mut state = with_two();
        assert_eq!(state.pending.len(), 2);
        assert_eq!((state.pending[0].size, state.pending[1].size), (714_044, 0));
        assert_eq!(state.notices.len(), 1);
        assert_eq!(state.next_job(NOW + 1), Job::Nothing);
        state.ask(Request::Install(vec!["rip2".into()]), NOW);
        assert_eq!(state.next_job(NOW), install("rip2"));
        state.advance("rip2", 40);
        assert_eq!(state.installing(), Some(("rip2", 40)));
        // Asking for all does not start again the one in progress.
        state.ask(Request::Install(Vec::new()), NOW);
        assert_eq!(state.installing(), Some(("rip2", 40)));
        state.finish("rip2", Outcome::Installed(Some("v0.9.8".into())), NOW);
        assert_eq!(state.history[0].to, "v0.9.8");
        assert_eq!(state.next_job(NOW), install("zet"));
        state.finish("zet", Outcome::Failed("sin red".into()), NOW);
        assert_eq!(state.next_job(NOW), Job::Nothing);
        assert_eq!(state.pending[0].status, Status::Failed("sin red".into()));
    }

    #[test]
    fn it_installs_alone_if_it_is_told_to() {
        let mut state = with_two();
        state.ask(Request::Automatic(true), NOW);
        assert_eq!(state.next_job(NOW), install("zet"));
        state.finish("zet", Outcome::Open, NOW);
        assert_eq!(state.next_job(NOW), install("rip2"));
        state.finish("rip2", Outcome::Failed(String::new()), NOW);
        // The open one is tried again later; the one that failed, after the next search.
        assert_eq!(state.next_job(NOW + 60), Job::Nothing);
        assert_eq!(state.next_job(NOW + WHILE_OPEN), install("zet"));
        state.finish("zet", Outcome::Installed(None), NOW);
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.next_job(NOW + EVERY), Job::Search);
    }

    #[test]
    fn paused_it_only_does_what_it_is_asked() {
        let mut state = with_two();
        state.ask(Request::Automatic(true), NOW);
        state.ask(Request::Pause(true), NOW);
        assert_eq!(state.next_job(NOW + DAY), Job::Nothing);
        state.ask(Request::Install(vec!["zet".into()]), NOW);
        assert_eq!(state.next_job(NOW + DAY), install("zet"));
        state.finish("zet", Outcome::Installed(None), NOW);
        assert_eq!(state.next_job(NOW + PAUSE), Job::Search);
        // With the clock set back, a pause does not last for years.
        assert!(!state.is_paused(NOW - DAY));
    }

    #[test]
    fn a_failed_search_is_tried_again() {
        let mut state = with_two();
        let start = NOW + EVERY;
        assert_eq!(state.next_job(start), Job::Search);
        state.found(Err("sin red".into()), start);
        // What was already known is not lost.
        assert_eq!((state.pending.len(), state.last_search), (2, NOW));
        assert_eq!(state.next_job(start + 59), Job::Nothing);
        assert_eq!(state.next_job(start + 60), Job::Search);
        state.found(Err("sin red".into()), start + 60);
        assert_eq!(state.next_job(start + 120), Job::Nothing);
        state.ask(Request::Search, start);
        assert_eq!(state.next_job(start + 120), Job::Search);
        state.found(Ok(Report::default()), start + 120);
        assert_eq!((state.error, state.pending.len()), (None, 0));
    }

    #[test]
    fn it_is_kept_and_told_without_losing_anything() {
        let mut state = with_two();
        state.pending[0].status = Status::Failed("uno\tdos\r\ntres".into());
        state.pending[1].status = Status::Installing(30);
        state.history.push(Entry {
            time: NOW,
            id: "a".into(),
            from: "1".into(),
            to: "2".into(),
            error: None,
        });
        let mut read = State::read(&state.write());
        assert_eq!(
            read.pending[0].status,
            Status::Failed("uno dos  tres".into())
        );
        read.pending[0].status = state.pending[0].status.clone();
        assert_eq!(read, state);
        read.restart();
        assert_eq!(read.pending[1].status, Status::Pending);
        for request in [
            Request::Status,
            Request::Search,
            Request::Install(Vec::new()),
            Request::Install(vec!["a".into(), "b".into()]),
            Request::Automatic(true),
            Request::Pause(false),
        ] {
            assert_eq!(Request::read(&request.write()), Some(request));
        }
        assert_eq!(Request::read("format\tC:"), None);
    }

    #[test]
    fn what_gestor_writes_is_understood() {
        let output = "zet v2.1.0: bajando 0,8 MB 10% 20% 30%";
        assert_eq!(percentage(output), Some(30));
        assert_eq!(percentage("zet: ya está"), None);
        assert_eq!(downloaded(output, "zet").as_deref(), Some("v2.1.0"));
        assert_eq!(downloaded("zet: ya está la versión v2", "zet"), None);
        let output = "bajando 10%\r\nError: no hay red\r\n";
        assert_eq!(failure(output).as_deref(), Some("no hay red"));
    }
}
