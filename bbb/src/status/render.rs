//! Text and JSON rendering for `bbb --status`.

use std::{array, fmt::Write as FmtWrite, io, io::IsTerminal};

use jiff::{Timestamp, tz::TimeZone};
use mpath_link::LinkAddr;

use super::{ClientKind, ClientPhase, ClientStat, DaemonStat, PathRow, Report, unix_now};

/// Number of columns in the per-path table.
const COL_CNT: usize = 12;

fn human_dur(sec: u64) -> String {
  if sec < 60 {
    return format!("{sec}s");
  }
  let min = sec / 60;
  if min < 60 {
    // Drop the seconds component when it is exactly zero (`60s` reads as `1m`).
    return match sec % 60 {
      0 => format!("{min}m"),
      rest => format!("{min}m{rest}s"),
    };
  }
  let hour = min / 60;
  if hour < 24 {
    return format!("{hour}h{}m", min % 60);
  }
  let (day, hour_rest) = (hour / 24, hour % 24);
  if hour_rest == 0 {
    format!("{day}d")
  } else {
    format!("{day}d{hour_rest}h")
  }
}

fn human_byte(byte: u64) -> String {
  const KIB: u64 = 1024;
  const MIB: u64 = KIB * 1024;
  const GIB: u64 = MIB * 1024;
  if byte < KIB {
    return format!("{byte} B");
  }
  if byte < MIB {
    return format!("{:.1} KiB", byte as f64 / KIB as f64);
  }
  if byte < GIB {
    return format!("{:.1} MiB", byte as f64 / MIB as f64);
  }
  format!("{:.1} GiB", byte as f64 / GIB as f64)
}

fn human_ms(us: u32) -> String {
  if us == 0 {
    return "—".to_owned();
  }
  format!("{:.0}ms", f64::from(us) / 1000.0)
}

fn human_loss(ppm: u32) -> String {
  format!("{:.2}%", f64::from(ppm) / 10_000.0)
}

fn fmt_addr(addr: Option<&LinkAddr>) -> String {
  let Some(sa) = addr.and_then(|a| a.to_socket_addr().ok()) else {
    return "—".to_owned();
  };
  // A socket bound to the wildcard address only shows the ephemeral port it picked.
  if sa.ip().is_unspecified() {
    return format!(":{}", sa.port());
  }
  sa.to_string()
}

fn path_state_label(code: u8) -> &'static str {
  match mpath_core::PathState::from_code(code) {
    Some(mpath_core::PathState::Probe) => "probe",
    Some(mpath_core::PathState::Active) => "active",
    Some(mpath_core::PathState::Standby) => "standby",
    Some(mpath_core::PathState::Draining) => "draining",
    Some(mpath_core::PathState::Closed) | None => "closed",
  }
}

fn lane_label(row: &PathRow) -> &'static str {
  match (row.reliable, row.ipv6) {
    (true, true) => "tcp6",
    (true, false) => "tcp4",
    (false, true) => "udp6",
    (false, false) => "udp4",
  }
}

/// Text styling used by the human renderer; disabled when stdout is not a TTY.
#[derive(Clone, Copy, Debug)]
struct Style {
  color: bool,
}

impl Style {
  fn for_stdout() -> Self {
    Self {
      color: io::stdout().is_terminal(),
    }
  }

  fn wrap(&self, code: &str, text: &str) -> String {
    if self.color {
      format!("\x1b[{code}m{text}\x1b[0m")
    } else {
      text.to_owned()
    }
  }

  fn head(&self, text: &str) -> String {
    self.wrap("1;32", text)
  }

  fn dim(&self, text: &str) -> String {
    self.wrap("2", text)
  }

  fn phase(&self, phase: u8, text: &str) -> String {
    match ClientPhase::from_code(phase) {
      Some(ClientPhase::Connected) => self.wrap("32", text),
      Some(ClientPhase::Connecting | ClientPhase::Reconnecting) => self.wrap("33", text),
      _ => self.wrap("31", text),
    }
  }

  fn state(&self, code: u8, text: &str) -> String {
    match mpath_core::PathState::from_code(code) {
      Some(mpath_core::PathState::Active) => self.wrap("32", text),
      Some(mpath_core::PathState::Standby | mpath_core::PathState::Probe) => self.wrap("33", text),
      Some(mpath_core::PathState::Draining) => self.wrap("36", text),
      _ => self.dim(text),
    }
  }
}

/// Pads `text` to `width` visible characters, ignoring ANSI escapes.
fn pad(text: &str, width: usize) -> String {
  let visible = text.chars().filter(|c| *c != '\x1b').count();
  if visible >= width {
    return text.to_owned();
  }
  let mut out = text.to_owned();
  for _ in 0..(width - visible) {
    out.push(' ');
  }
  out
}

fn render_client(style: Style, client: &ClientStat, out: &mut String) {
  let kind = ClientKind::from_code(client.mode).unwrap_or(ClientKind::Exec);
  let phase = ClientPhase::from_code(client.phase).unwrap_or(ClientPhase::Closed);
  let _ = writeln!(
    out,
    "{}  pid {}  → {}  {}  age {}  {}  rtt {}  loss {}  last-rx {}",
    style.head("client"),
    client.pid,
    client.peer,
    kind.label(),
    human_dur(client.age_sec),
    style.phase(client.phase, phase.label()),
    human_ms(client.srtt_us),
    human_loss(client.loss_ppm),
    if client.silence_ms == 0 {
      "<1ms".to_owned()
    } else {
      human_dur(u64::from(client.silence_ms) / 1000)
    },
  );
  let live_cnt = client
    .path_li
    .iter()
    .filter(|p| matches!(mpath_core::PathState::from_code(p.state), Some(s) if s.is_live()))
    .count();
  let mut detail = format!(
    "        tx {}  rx {}  paths {} (live {})",
    human_byte(client.tx_byte),
    human_byte(client.rx_byte),
    client.path_li.len(),
    live_cnt
  );
  if client.tcp_only {
    detail.push_str("  tcp-only");
  }
  if client.roam_attempt_cnt > 0 {
    let _ = write!(detail, "  re-punch {}", client.roam_attempt_cnt);
  }
  if client.roam_retry_sec > 0 {
    let _ = write!(detail, "  next in {}s", client.roam_retry_sec);
  }
  let _ = writeln!(out, "{detail}");

  if client.path_li.is_empty() {
    return;
  }
  let head: [&str; COL_CNT] = [
    "path", "slot", "lane", "state", "rtt", "loss", "cwnd", "inflight", "tx", "rx", "local",
    "peer",
  ];
  let mut row_li: Vec<[String; COL_CNT]> = Vec::with_capacity(client.path_li.len());
  let mut ordered: Vec<&PathRow> = client.path_li.iter().collect();
  // Live lanes first so the interesting rows stay on screen when a path list grows long.
  ordered.sort_by_key(|p| {
    let rank = match mpath_core::PathState::from_code(p.state) {
      Some(mpath_core::PathState::Active) => 0,
      Some(mpath_core::PathState::Standby | mpath_core::PathState::Probe) => 1,
      Some(mpath_core::PathState::Draining) => 2,
      _ => 3,
    };
    (rank, p.slot)
  });
  for (idx, path) in ordered.into_iter().enumerate() {
    row_li.push([
      format!("#{idx}"),
      path.slot.to_string(),
      lane_label(path).to_owned(),
      style.state(path.state, path_state_label(path.state)),
      human_ms(path.srtt_us),
      human_loss(path.loss_ppm),
      human_byte(path.cwnd),
      human_byte(path.inflight),
      human_byte(path.tx_byte),
      human_byte(path.rx_byte),
      fmt_addr(path.local.as_ref()),
      fmt_addr(Some(&path.remote)),
    ]);
  }
  let mut width = [0usize; COL_CNT];
  for (col, cell) in head.iter().enumerate() {
    width[col] = cell.chars().count();
  }
  for row in &row_li {
    for (col, cell) in row.iter().enumerate() {
      width[col] = width[col].max(cell.chars().filter(|c| *c != '\x1b').count());
    }
  }
  let line = |cells: &[String; COL_CNT]| {
    let mut s = String::from("        ");
    for (col, cell) in cells.iter().enumerate() {
      if col + 1 == cells.len() {
        s.push_str(cell);
      } else {
        s.push_str(&pad(cell, width[col]));
        s.push_str("  ");
      }
    }
    s
  };
  let head_cell: [String; COL_CNT] = array::from_fn(|i| style.dim(head[i]));
  let _ = writeln!(out, "{}", line(&head_cell));
  for row in &row_li {
    let _ = writeln!(out, "{}", line(row));
  }
}

fn render_daemon(style: Style, daemon: &DaemonStat, uptime_sec: u64, out: &mut String) {
  let _ = writeln!(
    out,
    "{}  pid {}  up {}  sessions {} (active {})  idle-exit {}",
    style.head("daemon"),
    daemon.pid,
    human_dur(uptime_sec),
    daemon.session_cnt,
    daemon.active_cnt,
    if daemon.idle_timeout_sec == 0 {
      "off".to_owned()
    } else {
      human_dur(daemon.idle_timeout_sec)
    },
  );
  let _ = writeln!(out, "  sock  {}", daemon.sock_path);
  if !daemon.udp_port_li.is_empty() {
    let _ = writeln!(out, "  udp   {}", join_port(&daemon.udp_port_li));
  }
  if !daemon.tcp_port_li.is_empty() {
    let _ = writeln!(out, "  tcp   {}", join_port(&daemon.tcp_port_li));
  }
}

fn join_port(port_li: &[u16]) -> String {
  let mut out = String::new();
  for (idx, port) in port_li.iter().enumerate() {
    if idx > 0 {
      out.push(' ');
    }
    let _ = write!(out, ":{port}");
  }
  out
}

/// Renders one host report as aligned plain text.
#[must_use]
pub fn human(host_label: &str, report: &Report, report_unix: u64) -> String {
  let style = Style::for_stdout();
  let mut out = String::new();
  let now = if report_unix == 0 {
    unix_now()
  } else {
    report_unix
  };
  let _ = writeln!(
    out,
    "{}",
    style.head(&format!("bbb status · {host_label} · {}", fmt_clock(now)))
  );
  if report.is_empty() {
    let _ = writeln!(
      out,
      "{}",
      style.dim("  no running bbb process (start one with `bbb <host>`, or `bbb --daemon`)")
    );
    return out;
  }
  if !report.daemon_li.is_empty() || !report.client_li.is_empty() {
    out.push('\n');
  }
  for daemon in &report.daemon_li {
    render_daemon(style, daemon, now.saturating_sub(daemon.start_unix), &mut out);
    out.push('\n');
  }
  for (idx, client) in report.client_li.iter().enumerate() {
    render_client(style, client, &mut out);
    if idx + 1 < report.client_li.len() {
      out.push('\n');
    }
  }
  out
}

fn fmt_clock(unix: u64) -> String {
  let sec = i64::try_from(unix).unwrap_or(0);
  Timestamp::from_second(sec)
    .map(|ts| ts.to_zoned(TimeZone::system()))
    .map(|zoned| zoned.strftime("%Y-%m-%d %H:%M:%S").to_string())
    .unwrap_or_else(|_| unix.to_string())
}

fn json_escape(text: &str) -> String {
  let mut out = String::with_capacity(text.len() + 2);
  out.push('"');
  for ch in text.chars() {
    match ch {
      '"' => out.push_str("\\\""),
      '\\' => out.push_str("\\\\"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      c if (c as u32) < 0x20 => {
        let _ = write!(out, "\\u{:04x}", c as u32);
      }
      c => out.push(c),
    }
  }
  out.push('"');
  out
}

fn json_path(path: &PathRow) -> String {
  format!(
    "{{\"slot\":{},\"state\":{},\"lane\":{},\"srtt_us\":{},\"loss_ppm\":{},\"cwnd\":{},\"inflight\":{},\"tx_byte\":{},\"rx_byte\":{},\"mtu\":{},\"local\":{},\"remote\":{}}}",
    path.slot,
    path.state,
    json_escape(lane_label(path)),
    path.srtt_us,
    path.loss_ppm,
    path.cwnd,
    path.inflight,
    path.tx_byte,
    path.rx_byte,
    path.mtu,
    json_escape(&fmt_addr(path.local.as_ref())),
    json_escape(&fmt_addr(Some(&path.remote))),
  )
}

/// Renders one host report as a single JSON object for scripts and remote merges.
#[must_use]
pub fn json(host_label: &str, report: &Report, report_unix: u64) -> String {
  let now = if report_unix == 0 {
    unix_now()
  } else {
    report_unix
  };
  let mut out = String::with_capacity(1024);
  let _ = write!(
    out,
    "{{\"host\":{},\"now\":{},\"daemon\":[",
    json_escape(host_label),
    now
  );
  for (idx, daemon) in report.daemon_li.iter().enumerate() {
    if idx > 0 {
      out.push(',');
    }
    let udp: Vec<String> = daemon.udp_port_li.iter().map(u16::to_string).collect();
    let tcp: Vec<String> = daemon.tcp_port_li.iter().map(u16::to_string).collect();
    let _ = write!(
      out,
      "{{\"pid\":{},\"start_unix\":{},\"uptime_sec\":{},\"sock\":{},\"udp_port\":[{}],\"tcp_port\":[{}],\"session_cnt\":{},\"active_cnt\":{},\"idle_timeout_sec\":{}}}",
      daemon.pid,
      daemon.start_unix,
      now.saturating_sub(daemon.start_unix),
      json_escape(&daemon.sock_path),
      udp.join(","),
      tcp.join(","),
      daemon.session_cnt,
      daemon.active_cnt,
      daemon.idle_timeout_sec,
    );
  }
  out.push_str("],\"client\":[");
  for (idx, client) in report.client_li.iter().enumerate() {
    if idx > 0 {
      out.push(',');
    }
    let kind = ClientKind::from_code(client.mode).unwrap_or(ClientKind::Exec);
    let phase = ClientPhase::from_code(client.phase).unwrap_or(ClientPhase::Closed);
    let path_json: Vec<String> = client.path_li.iter().map(json_path).collect();
    let _ = write!(
      out,
      "{{\"pid\":{},\"uuid\":{},\"peer\":{},\"mode\":{},\"phase\":{},\"tcp_only\":{},\"age_sec\":{},\"silence_ms\":{},\"srtt_us\":{},\"loss_ppm\":{},\"tx_byte\":{},\"rx_byte\":{},\"roam_attempt_cnt\":{},\"roam_retry_sec\":{},\"path\":[{}]}}",
      client.pid,
      json_escape(&hex_uuid(&client.uuid)),
      json_escape(&client.peer),
      json_escape(kind.label()),
      json_escape(phase.label()),
      client.tcp_only,
      client.age_sec,
      client.silence_ms,
      client.srtt_us,
      client.loss_ppm,
      client.tx_byte,
      client.rx_byte,
      client.roam_attempt_cnt,
      client.roam_retry_sec,
      path_json.join(","),
    );
  }
  out.push_str("]}");
  out
}

fn hex_uuid(uuid: &[u8; 16]) -> String {
  const HEX: &[u8; 16] = b"0123456789abcdef";
  let mut buf = [0u8; 32];
  for (idx, byte) in uuid.iter().enumerate() {
    buf[idx * 2] = HEX[usize::from(byte >> 4)];
    buf[idx * 2 + 1] = HEX[usize::from(byte & 0x0F)];
  }
  // SAFETY-free: the buffer only ever holds ASCII hex digits.
  String::from_utf8_lossy(&buf).into_owned()
}

