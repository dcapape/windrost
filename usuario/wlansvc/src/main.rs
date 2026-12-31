//! `wlansvc.exe`: the wifi service, which the kernel opens when there is a card. It has the profiles
//! in a file, listens to what happens in the card and answers the programs through a pipe.

mod system;

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{process, thread};
use system::{Disk, Pipe, Radio};
use wifi::service::{self, Request};
use wlansvc::Keeper;

/// A program that waits for something to happen is answered after this time even if nothing does.
const PATIENCE: Duration = Duration::from_secs(20);

struct Service {
    keeper: Mutex<Keeper<Radio, Disk>>,
    has_news: Condvar,
    start: Instant,
}

impl Service {
    fn keeper(&self) -> MutexGuard<'_, Keeper<Radio, Disk>> {
        self.keeper.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> u64 {
        // It would take millions of years not to fit.
        self.start.elapsed().as_millis() as u64
    }

    /// What happens in the card. It ends if there is none.
    fn listen(&self) {
        const PAUSE: Duration = Duration::from_millis(500);
        while let Ok(event) = system::wait(PAUSE) {
            let mut keeper = self.keeper();
            let now = self.now();
            match event {
                Some(system::Event::Of(event)) => keeper.receive(&event, now),
                Some(system::Event::Switched(is_on)) => keeper.switched(is_on),
                None => {}
            }
            keeper.tick(now);
            drop(keeper);
            self.has_news.notify_all();
        }
    }

    /// The question of a program, and its answer.
    fn attend(&self, pipe: &Pipe) -> Option<()> {
        let request = Request::read(&pipe.read()?)?;
        let mut keeper = self.keeper();
        if let Request::Notices(after) = request {
            let is_calm = |keeper: &mut Keeper<_, _>| keeper.notices(after).1.is_empty();
            let waited = self.has_news.wait_timeout_while(keeper, PATIENCE, is_calm);
            keeper = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        let answer = keeper.answer(request, self.now());
        drop(keeper);
        self.has_news.notify_all();
        pipe.write(&service::write_answer(&answer))
    }
}

fn main() {
    let Some(disk) = Disk::open() else {
        eprintln!("Esto solo funciona en windrost.");
        process::exit(1);
    };
    let service: &Service = Box::leak(Box::new(Service {
        keeper: Mutex::new(Keeper::new(Radio, disk)),
        has_news: Condvar::new(),
        start: Instant::now(),
    }));
    thread::spawn(move || {
        while let Some(pipe) = Pipe::listen() {
            // Without memory for a thread, that program is left without an answer.
            _ = thread::Builder::new().spawn(move || service.attend(&pipe));
        }
        eprintln!("No se puede escuchar a los programas.");
        process::exit(1);
    });
    service.listen();
    eprintln!("No hay ninguna tarjeta wifi.");
    process::exit(1);
}
