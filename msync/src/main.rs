#[global_allocator]
static ALLOC: rusty_alloc_api::RustyAlloc = rusty_alloc_api::RustyAlloc;

use std::process::exit;

use log::{LevelFilter, set_max_level};
use msync::{
  EXIT_OK, Error,
  cli::{CommandOpt, build_cli, parse_match},
  json::format_stat_json,
  runner::run_command,
};

fn main() {
  log_init::init();
  exit(exec());
}

fn exec() -> i32 {
  let Some(matched) = clap_args::parse!(build_cli) else {
    return EXIT_OK;
  };
  let cmd = match parse_match(&matched) {
    Ok(cmd) => cmd,
    Err(err) => return fail(&err),
  };
  let (json, quiet, verbose) = common_flags(&cmd);
  // The stdio client reserves stdout for the MPCTL1 control stream.
  let out_to_stderr = matches!(cmd, CommandOpt::ClientStdio(_));
  if json || quiet || matches!(cmd, CommandOpt::Server(_) | CommandOpt::ClientStdio(_)) {
    set_max_level(LevelFilter::Off);
  }
  let emit = |line: String| {
    if out_to_stderr {
      eprintln!("{line}");
    } else {
      println!("{line}");
    }
  };
  match run_command(cmd) {
    Ok(Some(stat)) => {
      if json {
        emit(format_stat_json(&stat));
      } else if !quiet {
        if stat.dry_run {
          emit(format!(
            "msync dry-run files={} push={} pull={} delete={} elapsed_ms={}",
            stat.total_files,
            stat.planned_push_li.len(),
            stat.planned_pull_li.len(),
            stat.planned_delete_li.len(),
            stat.elapsed_ms,
          ));
          if verbose {
            for p in &stat.planned_push_li {
              emit(format!("  > {p}"));
            }
            for p in &stat.planned_pull_li {
              emit(format!("  < {p}"));
            }
            for p in &stat.planned_delete_li {
              emit(format!("  * delete {p}"));
            }
          }
        } else {
          emit(format!(
            "msync ok files={} logical_bytes={} wire_bytes={} reused_bytes={} elapsed_ms={} throughput_mbps={:.3}",
            stat.total_files,
            stat.logical_bytes,
            stat.wire_bytes,
            stat.reused_bytes,
            stat.elapsed_ms,
            stat.throughput_mbps,
          ));
        }
      }
      EXIT_OK
    }
    Ok(None) => EXIT_OK,
    Err(err) => fail(&err),
  }
}

fn common_flags(cmd: &CommandOpt) -> (bool, bool, bool) {
  let c = match cmd {
    CommandOpt::Serve(o) => &o.common,
    CommandOpt::Push(o) => &o.common,
    CommandOpt::Pull(o) => &o.common,
    CommandOpt::Sync(o) => &o.common,
    CommandOpt::SshTransfer(o) => &o.common,
    CommandOpt::Server(o) => &o.common,
    CommandOpt::Probe(o) => &o.common,
    CommandOpt::ClientStdio(o) => &o.common,
  };
  (c.json, c.quiet, c.verbose)
}

fn fail(err: &Error) -> i32 {
  eprintln!("msync: {err}");
  err.exit_code()
}
