//! Sustained phonetic-typing memory benchmark for the low-level hook popup.
//!
//! This example drives the real UI-side candidate path — engine suggestions,
//! bounded `CandidateCard`, `hook_candidates::show_candidates` / immediate
//! `hide_candidates`, and the asynchronous working-set trimmer — without
//! installing a global hook or sending synthetic keys to another application.
//! It measures the process's resident working set on every key and after each
//! word commit and prints the minimum, mean, maximum and post-commit figures.
//!
//! Run from the workspace root:
//!
//! ```text
//! cargo run --release -p avro-ui --features topbar,settings \
//!     --example typing_memory_bench -- --words 80
//! ```
//!
//! The example exits non-zero when the sustained-typing working set exceeds
//! the 4 MB budget or a post-commit sample exceeds 1.5 MB.

#[cfg(windows)]
fn main() {
    imp::main();
}

#[cfg(not(windows))]
fn main() {
    println!("typing_memory_bench is a Windows-only benchmark.");
}

#[cfg(windows)]
mod imp {
    use std::mem::size_of;
    use std::time::{Duration, Instant};

    use avro_core::suggestion::{MAX_CANDIDATES, SuggestionOptions, suggest};
    use avro_hook::candidates::CardTheme;
    use avro_hook::windows::{CandidateCard, ScreenRect};
    use avro_ui::hook_candidates::{
        hide_candidates, set_candidate_selection, show_candidates, shutdown,
    };
    use avro_ui::memory::{trim_process_memory, trim_process_memory_async};
    use windows::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQueryEx};
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PSAPI_WORKING_SET_EX_INFORMATION,
        QueryWorkingSetEx,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };

    /// Bengali phonetic words exercising short, long, suffix and compound
    /// candidate shapes. Repeated to produce a sustained burst.
    const WORDS: &[&str] = &[
        "ami",
        "amar",
        "amader",
        "bhalo",
        "bhalobasha",
        "kotha",
        "kothagulo",
        "bangla",
        "bangladesh",
        "shadhinota",
        "shadhinotagulo",
        "dhonnobad",
        "assalamu",
        "kemon",
        "acho",
        "khub",
        "sundor",
        "desh",
        "prem",
        "valobashi",
        "tomake",
        "hridoy",
        "jibon",
        "shokal",
        "bhat",
        "mach",
        "pani",
        "khabar",
        "bari",
        "bondhu",
    ];

    const TYPING_BUDGET_MB: f64 = 4.0;
    const COMMIT_BUDGET_MB: f64 = 1.5;
    const MB: f64 = 1024.0 * 1024.0;

    #[derive(Clone, Copy)]
    struct Sample {
        working_set: usize,
        private_working_set: usize,
        peak_working_set: usize,
        private_bytes: usize,
    }

    /// Resident private pages, matching Task Manager's "Memory" column.
    ///
    /// `GetProcessMemoryInfo` reports the whole working set (shared DLL pages
    /// included) and private *committed* bytes, not private resident pages.
    /// `QueryWorkingSetEx` marks each resident page as shared or private; this
    /// sums the private ones over the process's committed address ranges.
    fn private_working_set() -> usize {
        // SAFETY: the current-process pseudo handle is valid for the query
        // functions and must not be closed.
        let process = unsafe { GetCurrentProcess() };
        let mut entries: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = Vec::new();
        let mut address = 0usize;
        loop {
            let mut info = MEMORY_BASIC_INFORMATION::default();
            // SAFETY: `info` is live storage of the documented size. A zero
            // return means the address range is no longer mapped.
            let written = unsafe {
                VirtualQueryEx(
                    process,
                    Some(address as *const core::ffi::c_void),
                    &raw mut info,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if written == 0 {
                break;
            }
            let base = info.BaseAddress as usize;
            let next = base.saturating_add(info.RegionSize);
            if info.State == MEM_COMMIT && info.RegionSize >= 4096 {
                let mut page = base;
                while page < next {
                    entries.push(PSAPI_WORKING_SET_EX_INFORMATION {
                        VirtualAddress: page as *mut core::ffi::c_void,
                        ..Default::default()
                    });
                    page = page.saturating_add(4096);
                }
            }
            if next <= address {
                break;
            }
            address = next;
        }
        if entries.is_empty() {
            return 0;
        }
        // SAFETY: `entries` is a live array of the documented element type and
        // its byte length is derived from that array.
        let _ = unsafe {
            QueryWorkingSetEx(
                process,
                entries.as_mut_ptr().cast(),
                u32::try_from(entries.len() * size_of::<PSAPI_WORKING_SET_EX_INFORMATION>())
                    .unwrap_or(u32::MAX),
            )
        };
        let mut private = 0usize;
        for entry in &entries {
            // SAFETY: `QueryWorkingSetEx` fills the union; reading the raw
            // flags is valid for every entry it returned.
            let flags = unsafe { entry.VirtualAttributes.Flags };
            let valid = flags & 1 != 0;
            // PSAPI_WORKING_SET_EX_BLOCK: Shared is bit 15.
            let shared = flags & (1 << 15) != 0;
            if valid && !shared {
                private += 4096;
            }
        }
        private
    }

    fn sample() -> Sample {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap_or(0),
            ..Default::default()
        };
        // SAFETY: the counters structure is live and sized in `cb`; the
        // current-process pseudo handle is valid and must not be closed.
        let _ = unsafe {
            GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), counters.cb)
        };
        Sample {
            working_set: counters.WorkingSetSize,
            private_working_set: private_working_set(),
            peak_working_set: counters.PeakWorkingSetSize,
            private_bytes: counters.PrivateUsage,
        }
    }

    /// Pumps this thread's Win32 messages, including the popup's reposition timer.
    fn pump_messages() {
        let mut message = MSG::default();
        // SAFETY: `message` is live out-storage owned by this thread.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
    }

    /// Waits for the background trimmer to settle and returns the lowest
    /// working set observed in the window.
    fn settle_after_commit() -> Sample {
        let mut lowest = sample();
        let deadline = Instant::now() + Duration::from_millis(120);
        while Instant::now() < deadline {
            pump_messages();
            std::thread::sleep(Duration::from_millis(5));
            let next = sample();
            if next.working_set < lowest.working_set {
                lowest = next;
            }
        }
        lowest
    }

    #[allow(clippy::cast_precision_loss)]
    fn mb(bytes: usize) -> f64 {
        bytes as f64 / MB
    }

    pub(super) fn main() {
        let mut words = 80_usize;
        let mut verbose = false;
        let mut warmup = true;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--words" => {
                    words = args
                        .next()
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(words)
                        .max(1);
                }
                "--verbose" => verbose = true,
                "--no-warmup" => warmup = false,
                "--help" | "-h" => {
                    println!(
                        "usage: typing_memory_bench [--words N] [--verbose] [--no-warmup]\n  N defaults to 80 (about 500 keystrokes); one uncounted warm-up word loads the dictionary and fonts"
                    );
                    return;
                }
                other => {
                    eprintln!("unknown argument: {other}");
                    std::process::exit(2);
                }
            }
        }

        let options = SuggestionOptions {
            include_english: true,
            include_emoji: true,
            limit: MAX_CANDIDATES,
            ..SuggestionOptions::default()
        };
        let anchor = ScreenRect {
            left: 320,
            top: 280,
            right: 340,
            bottom: 300,
        };

        // One uncounted warm-up word: the first lookup loads the dictionary and
        // the first popup loads the font/shaper runtime. Those are one-time
        // startup costs, not growth during sustained typing, so they are
        // reported separately and the steady-state budget is measured after
        // the warm-up has been trimmed.
        let mut cold_private_max = 0_usize;
        let mut cold_ws_max = 0_usize;
        if warmup {
            let mut prefix = String::new();
            for ch in "ami".chars() {
                prefix.push(ch);
                let list = suggest(&prefix, &options);
                let items: Vec<String> = list
                    .candidates()
                    .iter()
                    .take(MAX_CANDIDATES)
                    .map(|candidate| candidate.text().to_owned())
                    .collect();
                show_candidates(CandidateCard::from_items(items, 0, anchor, CardTheme::Auto));
                pump_messages();
                let now = sample();
                cold_private_max = cold_private_max.max(now.private_working_set);
                cold_ws_max = cold_ws_max.max(now.working_set);
            }
            hide_candidates();
            pump_messages();
            let _ = settle_after_commit();
        }

        // Start the measured run from a clean, trimmed working set to make the
        // incremental footprint of sustained typing visible.
        trim_process_memory();
        std::thread::sleep(Duration::from_millis(50));
        pump_messages();
        let baseline = sample();
        println!(
            "cold warm-up (uncounted): total working set max {:.2} MB, private working set max {:.2} MB",
            mb(cold_ws_max),
            mb(cold_private_max)
        );
        println!(
            "steady-state baseline: working set {:.2} MB, private working set {:.2} MB, private bytes {:.2} MB",
            mb(baseline.working_set),
            mb(baseline.private_working_set),
            mb(baseline.private_bytes)
        );

        let mut keystrokes = 0_usize;
        let mut commits = 0_usize;
        let mut typing_total = 0_usize;
        let mut typing_max = 0_usize;
        let mut typing_min = usize::MAX;
        let mut typing_private_total = 0_usize;
        let mut typing_private_max = 0_usize;
        let mut typing_private_min = usize::MAX;
        let mut commit_total = 0_usize;
        let mut commit_max = 0_usize;
        let mut commit_min = usize::MAX;
        let mut commit_private_total = 0_usize;
        let mut commit_private_max = 0_usize;
        let mut commit_private_min = usize::MAX;
        let mut cards = 0_usize;
        let mut longest_card = 0_usize;
        let mut longest_prefix = String::new();
        let started = Instant::now();

        for round in 0..words {
            let word = WORDS[round % WORDS.len()];
            let mut prefix = String::new();
            for (index, ch) in word.chars().enumerate() {
                prefix.push(ch);
                let list = suggest(&prefix, &options);
                let items: Vec<String> = list
                    .candidates()
                    .iter()
                    .take(MAX_CANDIDATES)
                    .map(|candidate| candidate.text().to_owned())
                    .collect();
                let count = items.len();
                let card = CandidateCard::from_items(items, 0, anchor, CardTheme::Auto);
                show_candidates(card);
                pump_messages();
                keystrokes += 1;
                cards += 1;
                if count > longest_card {
                    longest_card = count;
                    longest_prefix = prefix.clone();
                }
                // Exercise the highlight path occasionally, as an arrow key or
                // pointer move does.
                if index == 1 && count > 1 {
                    set_candidate_selection(1);
                    pump_messages();
                    set_candidate_selection(0);
                    pump_messages();
                }

                let now = sample();
                typing_total += now.working_set;
                typing_max = typing_max.max(now.working_set);
                typing_min = typing_min.min(now.working_set);
                typing_private_total += now.private_working_set;
                typing_private_max = typing_private_max.max(now.private_working_set);
                typing_private_min = typing_private_min.min(now.private_working_set);
                if verbose {
                    println!(
                        "key {prefix:<16} candidates={count} ws={:.2} MB private-ws={:.2} MB committed={:.2} MB",
                        mb(now.working_set),
                        mb(now.private_working_set),
                        mb(now.private_bytes)
                    );
                }
            }

            // Word commit: Space/Enter/punctuation makes the engine finish the
            // word and hide the card. Release must be immediate and the trim
            // asynchronous.
            hide_candidates();
            trim_process_memory_async();
            pump_messages();
            commits += 1;
            let after = settle_after_commit();
            commit_total += after.working_set;
            commit_max = commit_max.max(after.working_set);
            commit_min = commit_min.min(after.working_set);
            commit_private_total += after.private_working_set;
            commit_private_max = commit_private_max.max(after.private_working_set);
            commit_private_min = commit_private_min.min(after.private_working_set);
            if verbose {
                println!(
                    "  commit {word:<16} ws={:.2} MB private-ws={:.2} MB committed={:.2} MB",
                    mb(after.working_set),
                    mb(after.private_working_set),
                    mb(after.private_bytes)
                );
            }
        }

        shutdown();
        let elapsed = started.elapsed();
        let final_sample = sample();
        let typing_mean = typing_total / keystrokes.max(1);
        let commit_mean = commit_total / commits.max(1);
        let typing_private_mean = typing_private_total / keystrokes.max(1);
        let commit_private_mean = commit_private_total / commits.max(1);

        println!();
        println!(
            "typed {keystrokes} keys across {commits} words in {:.2}s ({:.0} keys/s); {cards} cards rendered, longest list {longest_card} at '{longest_prefix}'",
            elapsed.as_secs_f64(),
            keystrokes as f64 / elapsed.as_secs_f64().max(0.001)
        );
        println!(
            "during typing: total working set min {:.2} / mean {:.2} / max {:.2} MB",
            mb(typing_min),
            mb(typing_mean),
            mb(typing_max)
        );
        println!(
            "during typing: private working set min {:.2} / mean {:.2} / max {:.2} MB (Task Manager 'Memory')",
            mb(typing_private_min),
            mb(typing_private_mean),
            mb(typing_private_max)
        );
        println!(
            "after commit:  total working set min {:.2} / mean {:.2} / max {:.2} MB",
            mb(commit_min),
            mb(commit_mean),
            mb(commit_max)
        );
        println!(
            "after commit:  private working set min {:.2} / mean {:.2} / max {:.2} MB",
            mb(commit_private_min),
            mb(commit_private_mean),
            mb(commit_private_max)
        );
        println!(
            "peak total working set over the whole run: {:.2} MB; committed private bytes at exit: {:.2} MB",
            mb(final_sample.peak_working_set.max(typing_max)),
            mb(final_sample.private_bytes)
        );

        // The budgets are stated for Task Manager's "Memory" figure, which is
        // the private working set. Total working set (shared DLL pages
        // included) is reported alongside rather than used as the budget.
        let typing_ok = mb(typing_private_max) <= TYPING_BUDGET_MB;
        let commit_ok = mb(commit_private_max) <= COMMIT_BUDGET_MB;
        println!(
            "typing private-working-set budget <= {TYPING_BUDGET_MB:.1} MB: {} ({:.2} MB max)",
            if typing_ok { "PASS" } else { "FAIL" },
            mb(typing_private_max)
        );
        println!(
            "commit private-working-set budget <= {COMMIT_BUDGET_MB:.1} MB: {} ({:.2} MB max)",
            if commit_ok { "PASS" } else { "FAIL" },
            mb(commit_private_max)
        );
        if !(typing_ok && commit_ok) {
            std::process::exit(1);
        }
    }
}
