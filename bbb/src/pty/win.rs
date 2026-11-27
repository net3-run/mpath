use std::{
  env,
  ffi::OsStr,
  io::Error as IoError,
  iter::once,
  mem::{size_of, zeroed},
  os::windows::ffi::OsStrExt,
  ptr::{null, null_mut},
  thread,
};

use bytes::Bytes;
use qio::chan::{AsyncRx, mpsc};
use windows_sys::Win32::{
  Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
  Security::SECURITY_ATTRIBUTES,
  Storage::FileSystem::{ReadFile, WriteFile},
  System::{
    Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole},
    Pipes::CreatePipe,
    Threading::{
      CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
      GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
      PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTUPINFOEXW, TerminateProcess,
      UpdateProcThreadAttribute, WaitForSingleObject,
    },
  },
};

use super::{PtyEvent, PtySpec};
use crate::{Error, Result};

const EVT_CAP: usize = 256;
const READ_CHUNK: usize = 16 * 1024;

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
  hpc: HPCON,
  in_wr: HANDLE,
  h_process: HANDLE,
  h_thread: HANDLE,
  rx: AsyncRx<mpsc::Ring<PtyEvent>>,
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
      if ok == 0 {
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
    let size = COORD {
      X: i16::try_from(col_cnt.max(1)).unwrap_or(i16::MAX),
      Y: i16::try_from(row_cnt.max(1)).unwrap_or(i16::MAX),
    };
    // SAFETY: `self.hpc` stays open until `terminate()`.
    let hr = unsafe { ResizePseudoConsole(self.hpc, size) };
    if hr < 0 {
      return Err(Error::Pty(format!(
        "ResizePseudoConsole failed: 0x{hr:08x}"
      )));
    }
    Ok(())
  }

  pub(super) async fn recv(&self) -> Option<PtyEvent> {
    self.rx.recv().await.ok()
  }

  pub(super) fn try_recv(&self) -> Option<PtyEvent> {
    self.rx.try_recv().ok()
  }

  pub(super) fn terminate(&mut self) {
    if self.closed {
      return;
    }
    self.closed = true;
    // SAFETY: terminating child process and closing ConPTY + handles idempotently.
    unsafe {
      let _ = TerminateProcess(self.h_process, 1);
      ClosePseudoConsole(self.hpc);
      let _ = CloseHandle(self.in_wr);
      let _ = CloseHandle(self.h_thread);
      let _ = CloseHandle(self.h_process);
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
      format!("\"{shell}\" -NoLogo -Command \"{joined}\"")
    }
  }
}

fn find_on_path(bin: &str) -> bool {
  let Some(path_var) = env::var_os("PATH") else {
    return false;
  };
  env::split_paths(&path_var).any(|dir| dir.join(bin).is_file())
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
  if unsafe { CreatePipe(&raw mut in_rd, &raw mut in_wr, &raw const sa, 0) } == 0
    || unsafe { CreatePipe(&raw mut out_rd, &raw mut out_wr, &raw const sa, 0) } == 0
  {
    return Err(Error::Io(IoError::last_os_error()));
  }

  let size = COORD {
    X: i16::try_from(spec.col_cnt.max(1)).unwrap_or(i16::MAX),
    Y: i16::try_from(spec.row_cnt.max(1)).unwrap_or(i16::MAX),
  };
  let mut hpc: HPCON = 0;
  // SAFETY: creating ConPTY bound to `in_rd` and `out_wr`.
  let hr = unsafe { CreatePseudoConsole(size, in_rd, out_wr, 0, &raw mut hpc) };
  unsafe {
    let _ = CloseHandle(in_rd);
    let _ = CloseHandle(out_wr);
  }
  if hr < 0 {
    unsafe {
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
    }
    return Err(Error::Pty(format!(
      "CreatePseudoConsole failed: 0x{hr:08x}"
    )));
  }

  let mut attr_size = 0usize;
  // SAFETY: query size for 1-attribute startup attribute list.
  unsafe {
    let _ = InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut attr_size);
  }
  let mut attr_buf = vec![0u64; attr_size.div_ceil(size_of::<u64>())];
  let attr_ptr = attr_buf.as_mut_ptr().cast();
  // SAFETY: initializing attribute list inside appropriately aligned buffer.
  if unsafe { InitializeProcThreadAttributeList(attr_ptr, 1, 0, &raw mut attr_size) } == 0
    || unsafe {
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
    unsafe {
      DeleteProcThreadAttributeList(attr_ptr);
      ClosePseudoConsole(hpc);
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
    }
    return Err(Error::Io(err));
  }

  let mut si: STARTUPINFOEXW = unsafe { zeroed() };
  si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
  si.lpAttributeList = attr_ptr;
  let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };
  let mut cmdline = to_wide(&default_win_cmdline(spec.cmd_li));

  // SAFETY: spawning ConPTY attached child process.
  let created = unsafe {
    CreateProcessW(
      null(),
      cmdline.as_mut_ptr(),
      null(),
      null(),
      0,
      EXTENDED_STARTUPINFO_PRESENT,
      null(),
      null(),
      &raw const si.StartupInfo,
      &raw mut pi,
    )
  };
  unsafe {
    DeleteProcThreadAttributeList(attr_ptr);
  }
  if created == 0 {
    let err = IoError::last_os_error();
    unsafe {
      ClosePseudoConsole(hpc);
      let _ = CloseHandle(in_wr);
      let _ = CloseHandle(out_rd);
    }
    return Err(Error::Io(err));
  }

  let (tx, rx) = mpsc::bounded_block_async(EVT_CAP);
  let out_rd_usize = out_rd as usize;
  let proc_usize = pi.hProcess as usize;
  thread::Builder::new()
    .name("bbb-conpty-rx".into())
    .spawn(move || {
      let out_rd_h = out_rd_usize as HANDLE;
      let proc_h = proc_usize as HANDLE;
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
        if tx
          .send(PtyEvent::Output(Bytes::copy_from_slice(
            &buf[..read_n as usize],
          )))
          .is_err()
        {
          break;
        }
      }
      // SAFETY: closing output read handle and awaiting exit status once pipe closes.
      unsafe {
        let _ = CloseHandle(out_rd_h);
        if WaitForSingleObject(proc_h, INFINITE) == WAIT_OBJECT_0 {
          let mut code = 0u32;
          if GetExitCodeProcess(proc_h, &raw mut code) != 0 {
            let _ = tx.send(PtyEvent::Exit(code as i32));
          }
        }
      }
    })
    .map_err(Error::Io)?;

  Ok(ImpSession {
    hpc,
    in_wr,
    h_process: pi.hProcess,
    h_thread: pi.hThread,
    rx,
    closed: false,
  })
}
