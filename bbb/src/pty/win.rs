use std::{
  env,
  ffi::{OsStr, OsString},
  io::Error as IoError,
  iter::once,
  mem::{size_of, zeroed},
  os::windows::ffi::OsStrExt,
  ptr::{null, null_mut},
  sync::mpsc::{Receiver, Sender, channel},
  thread::{self, JoinHandle},
  time::Duration,
};

use bytes::Bytes;
use hio::{
  chan::{AsyncRx, MTx, mpsc, mpsc::Ring},
  sync::Mutex,
};
use windows_sys::Win32::{
  Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
  Security::SECURITY_ATTRIBUTES,
  Storage::FileSystem::{ReadFile, WriteFile},
  System::{
    Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole},
    Pipes::CreatePipe,
    Threading::{
      CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessW, DeleteProcThreadAttributeList,
      EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
      InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
      STARTF_USESTDHANDLES, STARTUPINFOEXW, SetEvent, TerminateProcess, UpdateProcThreadAttribute,
      WaitForMultipleObjects, WaitForSingleObject,
    },
  },
};

use super::{PtyEvent, PtySpec};
use crate::{Error, Result, ps_encoded_cmd};

const EVT_CAP: usize = 256;
const READ_CHUNK: usize = 16 * 1024;
const PIPE_DRAIN_WAIT: Duration = Duration::from_secs(2);
const PROC_EXIT_WAIT_MS: u32 = 2000;

enum WinCtl {
  Resize(u16, u16),
  Terminate,
}

pub(super) struct ImpReactor;

impl ImpReactor {
  pub(super) fn new() -> Result<Self> {
    Ok(Self)
  }

  pub(super) fn spawn(&self, spec: &PtySpec<'_>) -> Result<ImpSession> {
    spawn_conpty(spec)
  }
}

pub(super) struct ImpSession {
  in_wr: HANDLE,
  ctl_tx: Sender<WinCtl>,
  ctl_ev: HANDLE,
  wait_handle: Option<JoinHandle<()>>,
  rx: Mutex<Option<AsyncRx<mpsc::Ring<PtyEvent>>>>,
  closed: bool,
}

impl ImpSession {
  pub(super) fn write(&mut self, data: &[u8]) -> Result<()> {
    if self.closed {
      return Err(Error::Closed);
    }
    let mut off = 0usize;
    while off < data.len() {
      let mut written = 0u32;
      let chunk = &data[off..];
      let len = u32::try_from(chunk.len()).unwrap_or(u32::MAX);
      // SAFETY: `in_wr` is a live anonymous pipe write handle owned by `ImpSession`.
      let ok = unsafe {
        WriteFile(
          self.in_wr,
          chunk.as_ptr(),
          len,
          &raw mut written,
          null_mut(),
        )
      };
      if ok == 0 || written == 0 {
        return Err(Error::Io(IoError::last_os_error()));
      }
      off += written as usize;
    }
    Ok(())
  }

  pub(super) fn resize(&mut self, col_cnt: u16, row_cnt: u16) -> Result<()> {
    if self.closed {
      return Err(Error::Closed);
    }
    if self.ctl_tx.send(WinCtl::Resize(col_cnt, row_cnt)).is_err() {
      return Err(Error::Closed);
    }
    // SAFETY: `ctl_ev` stays open until `terminate()` joins `wait_handle`.
    if unsafe { SetEvent(self.ctl_ev) } == 0 {
      return Err(Error::Io(IoError::last_os_error()));
    }
    Ok(())
  }

  pub(super) async fn recv(&self) -> Option<PtyEvent> {
    match self.rx.lock().await.as_mut() {
      Some(rx) => rx.recv().await.ok(),
      None => None,
    }
  }

  pub(super) fn try_recv(&self) -> Option<PtyEvent> {
    self
      .rx
      .try_lock()
      .ok()
      .and_then(|rx| rx.as_ref().and_then(|rx| rx.try_recv().ok()))
  }

  pub(super) fn terminate(&mut self) {
    if self.closed {
      return;
    }
    self.closed = true;
    // Drop receiver first so full ring buffer sends in reader/waiter threads unblock immediately.
    drop(self.rx.take());
    let _ = self.ctl_tx.send(WinCtl::Terminate);
    // SAFETY: signal wait thread to terminate child and close ConPTY cleanly.
    unsafe {
      let _ = SetEvent(self.ctl_ev);
      let _ = CloseHandle(self.in_wr);
    }
    if let Some(handle) = self.wait_handle.take() {
      let _ = handle.join();
    }
    // SAFETY: `wait_handle` has exited and no longer accesses `ctl_ev`.
    unsafe {
      let _ = CloseHandle(self.ctl_ev);
    }
  }
}

impl Drop for ImpSession {
  fn drop(&mut self) {
    self.terminate();
  }
}

fn to_wide(s: &str) -> Vec<u16> {
  OsStr::new(s).encode_wide().chain(once(0)).collect()
}

fn default_win_cmdline(cmd_li: &[String]) -> String {
  let shell = ["pwsh.exe", "powershell.exe"]
    .into_iter()
    .find(|bin| find_on_path(bin))
    .map(str::to_string)
    .unwrap_or_else(|| env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string()));
  if cmd_li.is_empty() {
    shell
  } else {
    let joined = cmd_li.join(" ");
    let low = shell.to_ascii_lowercase();
    if low.ends_with("cmd.exe") {
      format!("\"{shell}\" /C {joined}")
    } else {
      let encoded = ps_encoded_cmd(&joined);
      format!("\"{shell}\" -NoLogo -NoProfile -EncodedCommand {encoded}")
    }
  }
}

/// Builds a sorted UTF-16LE double-NUL-terminated environment block with `TERM` and `COLORTERM`.
///
/// `env::vars()` panics on values that are not valid Unicode; the block is UTF-16, so wide
/// `OsString` entries are encoded directly instead.
fn build_win_env_block(term: &str) -> Vec<u16> {
  let mut entry_li: Vec<(OsString, OsString)> = env::vars_os()
    .filter(|(k, _)| {
      !k.as_os_str().eq_ignore_ascii_case("TERM")
        && !k.as_os_str().eq_ignore_ascii_case("COLORTERM")
    })
    .collect();
  entry_li.push((OsString::from("TERM"), OsString::from(term)));
  entry_li.push((OsString::from("COLORTERM"), OsString::from("truecolor")));
  entry_li.sort_by(|a, b| {
    a.0
      .to_string_lossy()
      .to_ascii_uppercase()
      .cmp(&b.0.to_string_lossy().to_ascii_uppercase())
  });
  let mut block = Vec::with_capacity(2048);
  for (k, v) in entry_li {
    block.extend(k.encode_wide());
    block.push(u16::from(b'='));
    block.extend(v.encode_wide());
    block.push(0);
  }
  block.push(0);
  block
}

fn find_on_path(bin: &str) -> bool {
  let Some(path_var) = env::var_os("PATH") else {
    return false;
  };
  env::split_paths(&path_var).any(|dir| dir.join(bin).is_file())
}

fn wait_and_drain_conpty(
  hpc: HPCON,
  proc_h: HANDLE,
  thread_h: HANDLE,
  ctl_rx: Receiver<WinCtl>,
  ctl_ev: HANDLE,
  rx_done_rx: Receiver<()>,
  tx: MTx<Ring<PtyEvent>>,
) {
  let wait_li = [proc_h, ctl_ev];
  let mut forced_stop = false;

  loop {
    // SAFETY: `proc_h` and `ctl_ev` remain live throughout this wait loop.
    let signaled = unsafe { WaitForMultipleObjects(2, wait_li.as_ptr(), 0, INFINITE) };
    if signaled == WAIT_OBJECT_0 {
      break;
    }
    if signaled != WAIT_OBJECT_0 + 1 {
      // SAFETY: terminates child before closing ConPTY if wait fails unexpectedly.
      unsafe {
        let _ = TerminateProcess(proc_h, 1);
      }
      break;
    }
    while let Ok(cmd) = ctl_rx.try_recv() {
      match cmd {
        WinCtl::Resize(col_cnt, row_cnt) => {
          let size = COORD {
            X: i16::try_from(col_cnt.max(1)).unwrap_or(i16::MAX),
            Y: i16::try_from(row_cnt.max(1)).unwrap_or(i16::MAX),
          };
          // SAFETY: this thread exclusively owns `hpc` until closing it below.
          let _ = unsafe { ResizePseudoConsole(hpc, size) };
        }
        WinCtl::Terminate => {
          forced_stop = true;
        }
      }
    }
    if forced_stop {
      // SAFETY: terminates child before closing ConPTY.
      unsafe {
        let _ = TerminateProcess(proc_h, 1);
      }
      break;
    }
  }

  let mut exit_code = 1u32;
  // SAFETY: collects exit status, then closes ConPTY so `conhost.exe` releases stdout pipe EOF.
  unsafe {
    let _ = WaitForSingleObject(proc_h, PROC_EXIT_WAIT_MS);
    let _ = GetExitCodeProcess(proc_h, &raw mut exit_code);
    ClosePseudoConsole(hpc);
  }
  let _ = rx_done_rx.recv_timeout(PIPE_DRAIN_WAIT);
  if !forced_stop {
    let _ = tx.send(PtyEvent::Exit(exit_code as i32));
  }
  // SAFETY: release process and main thread handles after exit collection.
  unsafe {
    let _ = CloseHandle(thread_h);
    let _ = CloseHandle(proc_h);
  }
}

fn spawn_conpty(spec: &PtySpec<'_>) -> Result<ImpSession> {
  let mut in_rd: HANDLE = INVALID_HANDLE_VALUE;
  let mut in_wr: HANDLE = INVALID_HANDLE_VALUE;
  let mut out_rd: HANDLE = INVALID_HANDLE_VALUE;
  let mut out_wr: HANDLE = INVALID_HANDLE_VALUE;
  let sa = SECURITY_ATTRIBUTES {
    nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
    lpSecurityDescriptor: null_mut(),
    bInheritHandle: 0,
  };
  // SAFETY: allocating anonymous pipes for ConPTY stdio.
  if unsafe { CreatePipe(&raw mut in_rd, &raw mut in_wr, &raw const sa, 0) } == 0 {
    return Err(Error::Io(IoError::last_os_error()));
  }
  // SAFETY: allocating stdout anonymous pipe for ConPTY.
  if unsafe { CreatePipe(&raw mut out_rd, &raw mut out_wr, &raw const sa, 0) } == 0 {
    let err = IoError::last_os_error();
    // SAFETY: release first pipe pair before returning error.
    unsafe {
      let _ = CloseHandle(in_rd);
      let _ = CloseHandle(in_wr);
    }
    return Err(Error::Io(err));
  }

  let size = COORD {
    X: i16::try_from(spec.col_cnt.max(1)).unwrap_or(i16::MAX),
    Y: i16::try_from(spec.row_cnt.max(1)).unwrap_or(i16::MAX),
  };
  let mut hpc: HPCON = 0;
  // SAFETY: creating ConPTY bound to `in_rd` and `out_wr`.
  let hr = unsafe { CreatePseudoConsole(size, in_rd, out_wr, 0, &raw mut hpc) };
  // SAFETY: ConPTY duplicated the pipe handles; our temporary ends are no longer needed.
  unsafe {
    let _ = CloseHandle(in_rd);
    let _ = CloseHandle(out_wr);
  }
  if hr < 0 {
    // SAFETY: releasing the remaining pipe ends after `CreatePseudoConsole` failed.
    unsafe {
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
    }
    return Err(Error::PseudoConsole(hr));
  }

  let mut attr_size = 0usize;
  // SAFETY: query size for 1-attribute startup attribute list.
  unsafe {
    let _ = InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut attr_size);
  }
  let mut attr_buf = vec![0u64; attr_size.div_ceil(size_of::<u64>())];
  let attr_ptr = attr_buf.as_mut_ptr().cast();
  // SAFETY: initializing attribute list inside appropriately aligned buffer.
  if unsafe { InitializeProcThreadAttributeList(attr_ptr, 1, 0, &raw mut attr_size) } == 0 {
    let err = IoError::last_os_error();
    // SAFETY: cleanup ConPTY and pipes without calling DeleteProcThreadAttributeList on uninit memory.
    unsafe {
      ClosePseudoConsole(hpc);
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
    }
    return Err(Error::Io(err));
  }
  // SAFETY: bind ConPTY handle to initialized attribute list.
  if unsafe {
    UpdateProcThreadAttribute(
      attr_ptr,
      0,
      PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
      hpc as *mut _,
      size_of::<HPCON>(),
      null_mut(),
      null_mut(),
    )
  } == 0
  {
    let err = IoError::last_os_error();
    // SAFETY: cleanup initialized attribute list, ConPTY and pipe handles after attribute failure.
    unsafe {
      DeleteProcThreadAttributeList(attr_ptr);
      ClosePseudoConsole(hpc);
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
    }
    return Err(Error::Io(err));
  }

  // SAFETY: `STARTUPINFOEXW` is plain-old-data and all-zero is a valid initial state.
  let mut si: STARTUPINFOEXW = unsafe { zeroed() };
  si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
  // Isolate child stdio from any redirected parent pipes so ConPTY owns all console I/O.
  si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
  si.lpAttributeList = attr_ptr;
  // SAFETY: `PROCESS_INFORMATION` is plain-old-data and all-zero is a valid initial state.
  let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };
  let mut cmdline = to_wide(&default_win_cmdline(spec.cmd_li));
  let env_block = build_win_env_block(spec.term);

  // SAFETY: spawning ConPTY attached child process.
  let created = unsafe {
    CreateProcessW(
      null(),
      cmdline.as_mut_ptr(),
      null(),
      null(),
      0,
      EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
      env_block.as_ptr().cast(),
      null(),
      &raw const si.StartupInfo,
      &raw mut pi,
    )
  };
  // SAFETY: the attribute list was initialized above and is not retained by the child.
  unsafe {
    DeleteProcThreadAttributeList(attr_ptr);
  }
  if created == 0 {
    let err = IoError::last_os_error();
    // SAFETY: releasing ConPTY and pipe handles after `CreateProcessW` failed.
    unsafe {
      ClosePseudoConsole(hpc);
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
    }
    return Err(Error::Io(err));
  }

  // SAFETY: creates an auto-reset unnamed event to wake `wait_and_drain_conpty` without atomics.
  let ctl_ev = unsafe { CreateEventW(null(), 0, 0, null()) };
  if ctl_ev.is_null() {
    let err = IoError::last_os_error();
    // SAFETY: releasing child, ConPTY and pipe handles after `CreateEventW` failed.
    unsafe {
      let _ = TerminateProcess(pi.hProcess, 1);
      ClosePseudoConsole(hpc);
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
      let _ = CloseHandle(pi.hThread);
      let _ = CloseHandle(pi.hProcess);
    }
    return Err(Error::Io(err));
  }

  let (tx, rx) = mpsc::bounded_block_async(EVT_CAP);
  let (ctl_tx, ctl_rx) = channel();
  let (rx_done_tx, rx_done_rx) = channel();

  let tx_out = tx.clone();
  let out_rd_usize = out_rd as usize;
  if let Err(err) = thread::Builder::new()
    .name("bbb-conpty-rx".into())
    .spawn(move || {
      let out_rd_h = out_rd_usize as HANDLE;
      let mut buf = vec![0u8; READ_CHUNK];
      loop {
        let mut read_n = 0u32;
        // SAFETY: synchronous pipe read from ConPTY output handle.
        let ok = unsafe {
          ReadFile(
            out_rd_h,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &raw mut read_n,
            null_mut(),
          )
        };
        if ok == 0 || read_n == 0 {
          break;
        }
        if tx_out
          .send(PtyEvent::Output(Bytes::copy_from_slice(
            &buf[..read_n as usize],
          )))
          .is_err()
        {
          break;
        }
      }
      // SAFETY: closes ConPTY stdout read handle before signaling `wait_and_drain_conpty`.
      unsafe {
        let _ = CloseHandle(out_rd_h);
      }
      let _ = rx_done_tx.send(());
    })
  {
    // SAFETY: terminate child and release all handles when reader thread spawn fails.
    unsafe {
      let _ = TerminateProcess(pi.hProcess, 1);
      ClosePseudoConsole(hpc);
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
      let _ = CloseHandle(pi.hThread);
      let _ = CloseHandle(pi.hProcess);
      let _ = CloseHandle(ctl_ev);
    }
    return Err(Error::Io(err));
  }

  let proc_usize = pi.hProcess as usize;
  let thread_usize = pi.hThread as usize;
  let ctl_ev_usize = ctl_ev as usize;
  let wait_handle = match thread::Builder::new()
    .name("bbb-conpty-wait".into())
    .spawn(move || {
      wait_and_drain_conpty(
        hpc,
        proc_usize as HANDLE,
        thread_usize as HANDLE,
        ctl_rx,
        ctl_ev_usize as HANDLE,
        rx_done_rx,
        tx,
      );
    }) {
    Ok(h) => h,
    Err(err) => {
      // SAFETY: terminate child and close ConPTY so reader thread observes pipe EOF and exits.
      unsafe {
        let _ = TerminateProcess(pi.hProcess, 1);
        ClosePseudoConsole(hpc);
        let _ = CloseHandle(in_wr);
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        let _ = CloseHandle(ctl_ev);
      }
      return Err(Error::Io(err));
    }
  };

  Ok(ImpSession {
    in_wr,
    ctl_tx,
    ctl_ev,
    wait_handle: Some(wait_handle),
    rx: Mutex::new(Some(rx)),
    closed: false,
  })
}
