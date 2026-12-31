//! Downloads to a file with `--fail` or `--location`, which is how most installers ask for them.
//! `rsurl` waits for the whole answer before deciding what to do with it, and does not keep more than
//! 256 MB. Here the answer goes to the file as it arrives, and with `--fail` nothing is written if the
//! server says that it failed.

use super::*;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Instant;

/// With HTTP/2, `rsurl` keeps the whole answer if it may be a redirection. With HTTP/1.1 it does not, so
/// that is what is used unless another one is asked for.
pub fn in_parts(req: rsurl::Request, args: &Args) -> rsurl::Request {
    let to_file = streams_to_file(args) || fails(args);
    if to_file && args.follow_redirects && args.http_version.is_none() {
        req.http11_only()
    } else {
        req
    }
}

/// The same as in `streams_to_file`, but with `--fail`. The rest of the options that need the whole
/// answer still wait for it: `-v` too, because this way there is nowhere to write what it says.
pub fn fails(args: &Args) -> bool {
    let to_file = args.remote_name || args.output.as_deref().is_some_and(|path| path != "-");
    to_file
        && args.fail
        && !args.fail_with_body
        && !args.include_headers
        && !args.remote_header_name
        && !args.digest
        && !args.verbose
        && !args.no_clobber
        && args.dump_header.is_none()
}

pub fn download(
    req: rsurl::Request,
    url: &Url,
    args: &Args,
    mut jar: Option<&mut CookieJar>,
) -> u8 {
    let (speed_limit, speed_time) = low_speed_params(args);
    let started = Instant::now();
    let mut attempt = 0;
    loop {
        let now = Instant::now();
        let status = Cell::new(0);
        // The file is not touched until it is known that the answer is good.
        let output: RefCell<Option<(DownloadSink, Option<PathBuf>)>> = RefCell::new(None);
        let refused = Cell::new(None);
        let open = || {
            let (file, path) = open_download_output(url, args, false)?;
            let sink = DownloadSink::new(file, args, speed_limit, speed_time, now);
            *output.borrow_mut() = Some((sink, path));
            Ok(())
        };
        let result = req.clone().send_streaming_with(
            jar.as_deref_mut(),
            |head| status.set(head.status),
            |chunk| {
                if status.get() >= 400 {
                    return Ok(());
                }
                if output.borrow().is_none()
                    && let Err(code) = open()
                {
                    refused.set(Some(code));
                    return Err(rsurl::Error::Io(io::Error::other("no output")));
                }
                let mut output = output.borrow_mut();
                let (sink, _) = output.as_mut().expect("it has just been opened");
                sink.write_all(chunk).map_err(rsurl::Error::Io)
            },
        );
        // An empty file is a file too.
        let is_empty = result.as_ref().is_ok_and(|answer| answer.status < 400);
        if is_empty
            && output.borrow().is_none()
            && let Err(code) = open()
        {
            refused.set(Some(code));
        }
        if let Some(code) = refused.get() {
            // It has already said why.
            return code;
        }
        let (mut written, mut path) = (0, None);
        let mut unsaved = None;
        if let Some((mut sink, place)) = output.into_inner() {
            unsaved = sink.flush().err();
            (written, path) = (sink.written, place);
        }
        if args.progress_bar && !args.silent {
            eprintln!();
        }
        let result = match unsaved {
            Some(error) => result.and(Err(rsurl::Error::Io(error))),
            None => result,
        };

        let in_time = args
            .retry_max_time
            .is_none_or(|limit| started.elapsed().as_secs() < limit);
        let again = match &result {
            Ok(answer) => is_retryable_status(answer.status),
            Err(error) => should_retry_err(error, args),
        };
        if again && in_time && attempt < args.retry {
            attempt += 1;
            if show_errors(args) {
                let what = match &result {
                    Ok(answer) => format!("transient HTTP {}", answer.status),
                    Err(error) => error.to_string(),
                };
                eprintln!("curl: {what} — retry {attempt}/{}", args.retry);
            }
            std::thread::sleep(next_retry_delay(attempt, args));
            continue;
        }

        let elapsed = started.elapsed();
        return match result {
            Ok(answer) if answer.status >= 400 => {
                let text = format!(
                    "The requested URL returned error: {} {}",
                    answer.status, answer.reason
                );
                if show_errors(args) {
                    eprintln!("curl: {text}");
                }
                run_write_out_code(&answer, url, args, elapsed, 0, 22, &text);
                22
            }
            Ok(answer) => {
                if let (true, Some(path)) = (args.remote_time, &path) {
                    set_remote_time(&answer, path);
                }
                run_write_out(&answer, url, args, elapsed, written);
                0
            }
            Err(error) => {
                if let (true, Some(path)) = (args.remove_on_error, &path) {
                    let _ = std::fs::remove_file(path);
                }
                let code = download_error_code(&error, args, speed_limit, speed_time);
                write_out_failure(url, args, elapsed, code, &error.to_string());
                code
            }
        };
    }
}
