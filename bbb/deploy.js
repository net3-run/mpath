#!/usr/bin/env -S bun
import { chmod, copyFile, lstat, mkdir, rename } from 'node:fs/promises'
import { homedir } from 'node:os'
import { join, posix, resolve } from 'node:path'
import { confLoad } from '@i18n.site/rs.action/conf/load.js'
import { hostLookup } from '@i18n.site/rs.action/conf/host.js'

const BBB_DIR = import.meta.dirname,
  REPO_ROOT = resolve(BBB_DIR, '..'),
  HIO_ROOT = resolve(REPO_ROOT, '../../io/hio'),
  CACHE_DIR = join(REPO_ROOT, 'target/deploy-cache'),
  MODE_EXEC = 0o755,
  ERR_ARGS = 1,
  ERR_BUILD = 2,
  ERR_DEPLOY = 3,
  MAX_SSH_TRY = 2,
  SSH_CONNECT_SEC = 15,
  TARGET_WIN_X64 = 'x86_64-pc-windows-msvc',
  TARGET_WIN_ARM64 = 'aarch64-pc-windows-msvc',
  TARGET_MAC_ARM64 = 'aarch64-apple-darwin',
  TARGET_LINUX_X64_MUSL = 'x86_64-unknown-linux-musl',
  TARGET_LINUX_ARM64_MUSL = 'aarch64-unknown-linux-musl',
  shQuote = (val) => "'" + String(val).replaceAll("'", "'\"'\"'") + "'",
  SSH_OPT_LI = [
    '-o',
    'BatchMode=yes',
    '-o',
    'ControlMaster=no',
    '-o',
    'ControlPath=none',
    '-o',
    'ConnectTimeout=' + SSH_CONNECT_SEC,
    '-o',
    'ServerAliveInterval=10',
    '-o',
    'ServerAliveCountMax=3'
  ],
  SSH_OPT_STR = SSH_OPT_LI.join(' '),
  sshArgLi = (host_ssh) => ['ssh', '-n', ...SSH_OPT_LI, host_ssh],
  spawnCmd = async (
    argv_li,
    env_map = process.env,
    cwd = REPO_ROOT,
    stdin_data = null
  ) => {
    const proc = Bun.spawn(argv_li, {
        cwd,
        env: env_map,
        stdin: stdin_data ?? 'ignore',
        stdout: 'pipe',
        stderr: 'pipe'
      }),
      [code, stdout, stderr] = await Promise.all([
        proc.exited,
        new Response(proc.stdout).text(),
        new Response(proc.stderr).text()
      ])
    return [code, stdout.trim(), stderr.trim()]
  },
  sshRun = async (host, script_text) => {
    const cmd =
      'sh -c ' +
      shQuote(
        'printf %s ' +
          Buffer.from(script_text, 'utf8').toString('base64') +
          ' | (base64 -d 2>/dev/null || base64 -D) | sh'
      )
    let last_res = [255, '', '']
    for (let attempt = 0; attempt < MAX_SSH_TRY; ++attempt) {
      last_res = await spawnCmd([...sshArgLi(host.ssh), cmd])
      if (last_res[0] === 0 || attempt + 1 >= MAX_SSH_TRY) return last_res
      if (
        !last_res[2].includes('Connection timed out') &&
        !last_res[2].includes('banner exchange')
      ) {
        return last_res
      }
      await Bun.sleep(400)
    }
    return last_res
  },
  sshMust = async (host, script_text, label) => {
    const [code, stdout, stderr] = await sshRun(host, script_text)
    if (code !== 0) {
      throw [ERR_DEPLOY, host.name, label, code, stderr || stdout]
    }
    return stdout
  },
  hostBinName = (target) => (target.includes('windows') ? 'bbb.exe' : 'bbb'),
  localArtifactPath = (target) => {
    const bin = hostBinName(target)
    return target
      ? join(REPO_ROOT, 'target', target, 'release', bin)
      : join(REPO_ROOT, 'target', 'release', bin)
  },
  hostTargetResolve = (host) => {
    const { is_local, target, distro, tag_li } = host
    if (is_local) return ''
    if (target) return target
    if (distro === 'windows') {
      return tag_li.includes('arm64') ? TARGET_WIN_ARM64 : TARGET_WIN_X64
    }
    if (distro === 'macos') return TARGET_MAC_ARM64
    return tag_li.includes('arm64')
      ? TARGET_LINUX_ARM64_MUSL
      : TARGET_LINUX_X64_MUSL
  },
  builderResolve = (host, target, conf) => {
    if (!target) return host
    const mapped = conf.build_map.get(target)
    if (mapped && conf.host_map.has(mapped))
      return hostLookup(conf.host_map, mapped)
    if (host.build) return host
    return hostLookup(conf.host_map, 'local')
  },
  buildLocal = async (local_host, target) => {
    const args = [
      'cargo',
      '+nightly',
      'build',
      '--release',
      '-p',
      'bbb',
      '--bin',
      'bbb'
    ]
    if (target) args.push('--target', target)
    const env_map = { ...process.env, ...local_host.env }
    delete env_map.RUSTC_WRAPPER
    // `ring` invokes `clang` (not `clang-cl`) on Windows, which rejects `/imsvc`.
    if (target === TARGET_WIN_ARM64 || target === TARGET_WIN_X64) {
      env_map.CC_PREFER_CLANG_CL_OVER_MSVC = '0'
      if (
        target === TARGET_WIN_ARM64 &&
        env_map.CFLAGS_aarch64_pc_windows_msvc?.includes('/imsvc')
      ) {
        env_map.CC_aarch64_pc_windows_msvc = 'clang'
        env_map.CFLAGS_aarch64_pc_windows_msvc =
          env_map.CFLAGS_aarch64_pc_windows_msvc.replaceAll(
            '/imsvc ',
            '-isystem '
          )
      } else if (
        target === TARGET_WIN_X64 &&
        env_map.CFLAGS_x86_64_pc_windows_msvc?.includes('/imsvc')
      ) {
        env_map.CC_x86_64_pc_windows_msvc = 'clang'
        env_map.CFLAGS_x86_64_pc_windows_msvc =
          env_map.CFLAGS_x86_64_pc_windows_msvc.replaceAll(
            '/imsvc ',
            '-isystem '
          )
      }
    }
    console.log('[build:local] target=' + (target || 'native'))
    const [code, stdout, stderr] = await spawnCmd(args, env_map, REPO_ROOT)
    if (code !== 0) {
      throw [ERR_BUILD, 'local', target || 'native', code, stderr || stdout]
    }
    return localArtifactPath(target)
  },
  treeTarZstSync = async (src_dir, host, dst_dir) => {
    const [ls_code, ls_out, ls_err] = await spawnCmd(
      ['git', 'ls-files', '-z', '-co', '--exclude-standard'],
      process.env,
      src_dir
    )
    if (ls_code !== 0) {
      throw [
        ERR_BUILD,
        host.name,
        'git ls-files ' + src_dir,
        ls_code,
        ls_err || ls_out
      ]
    }
    const rel_li = ls_out.split('\0').filter(Boolean),
      keep_li = []
    for (const rel of rel_li) {
      const st = await lstat(join(src_dir, rel)).catch(() => null)
      if (st && st.isFile() && !st.isSymbolicLink()) keep_li.push(rel)
    }
    const cmd =
        'cd ' +
        shQuote(src_dir) +
        ' && tar --null -T - -cf - | zstd -q -T0 -c' +
        ' | ssh ' +
        SSH_OPT_STR +
        ' ' +
        shQuote(host.ssh) +
        ' ' +
        shQuote(
          'sh -c ' +
            shQuote(
              'export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH" && mkdir -p ' +
                shQuote(dst_dir) +
                ' && find ' +
                shQuote(dst_dir) +
                ' -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +' +
                ' && zstd -d -q -c | tar -C ' +
                shQuote(dst_dir) +
                ' -xf -'
            )
        ),
      [code, stdout, stderr] = await spawnCmd(
        ['bash', '-c', cmd],
        process.env,
        src_dir,
        Buffer.from(keep_li.join('\0') + '\0', 'utf8')
      )
    if (code !== 0) {
      throw [ERR_BUILD, host.name, 'sync ' + src_dir, code, stderr || stdout]
    }
  },
  envExportLineLi = (env_obj = {}) =>
    Object.entries(env_obj)
      .filter(([, val]) => val !== undefined && val !== null)
      .map(([key, val]) => 'export ' + key + '=' + shQuote(String(val))),
  winLldFallbackLines = () => [
    'for d in "/c/Program Files (x86)/Microsoft Visual Studio"/*/*/VC/Tools/MSVC/*/bin/Host[Xx]64/x86 "/c/Program Files/Microsoft Visual Studio"/*/*/VC/Tools/MSVC/*/bin/Host[Xx]64/x86; do',
    '  if [ -f "$d/tbbmalloc.dll" ] && [ ! -f "${d%/x86}/x64/tbbmalloc.dll" ]; then export PATH="$PATH:$d"; break; fi',
    'done',
    'if [ -z "${CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER:-}" ] || [ -z "${AR_x86_64_pc_windows_msvc:-}" ]; then',
    '  HAS_MSPDB=0',
    '  for f in "/c/Program Files (x86)/Microsoft Visual Studio"/*/*/VC/Tools/MSVC/*/bin/Host[Xx]64/x64/mspdbcore.dll "/c/Program Files/Microsoft Visual Studio"/*/*/VC/Tools/MSVC/*/bin/Host[Xx]64/x64/mspdbcore.dll; do',
    '    if [ -f "$f" ]; then HAS_MSPDB=1; break; fi',
    '  done',
    '  if [ "$HAS_MSPDB" = "0" ]; then',
    '    SYSROOT=$( (rustc +nightly --print sysroot 2>/dev/null || rustc --print sysroot 2>/dev/null || true) | tr -d "\\r" )',
    '    if [ -n "$SYSROOT" ]; then',
    '      BIN_U="$(cygpath -u "$SYSROOT")/lib/rustlib/x86_64-pc-windows-msvc/bin"',
    '      if [ -z "${CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER:-}" ] && [ -f "$BIN_U/rust-lld.exe" ]; then',
    '        export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$(cygpath -w "$BIN_U/rust-lld.exe")"',
    '      fi',
    '      if [ -z "${AR_x86_64_pc_windows_msvc:-}" ] && [ -f "$BIN_U/llvm-ar.exe" ]; then',
    '        export AR_x86_64_pc_windows_msvc="$(cygpath -w "$BIN_U/llvm-ar.exe")"',
    '      fi',
    '    fi',
    '  fi',
    'fi'
  ],
  buildRemote = async (builder, target) => {
    const src_base = '/tmp/bbb-deploy-src',
      remote_mpath = src_base + '/net/mpath',
      remote_hio = src_base + '/io/hio',
      bin_name = hostBinName(target),
      cache_bin = join(
        CACHE_DIR,
        builder.name + '_' + (target || 'native') + '_' + bin_name
      )
    console.log('[build:' + builder.name + '] target=' + (target || 'native'))
    await treeTarZstSync(HIO_ROOT, builder, remote_hio)
    await treeTarZstSync(REPO_ROOT, builder, remote_mpath)
    const win_setup = builder.distro === 'windows' ? winLldFallbackLines() : [],
      build_script = [
        'set -eu',
        'ulimit -n 8192 2>/dev/null || ulimit -n 4096 2>/dev/null || true',
        'export PATH="$HOME/.cargo/bin:/opt/rust/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"',
        ...envExportLineLi(builder.env),
        ...win_setup,
        'cd ' + shQuote(remote_mpath),
        'env -u RUSTC_WRAPPER cargo +nightly build --release ' +
          (target ? '--target ' + shQuote(target) + ' ' : '') +
          '-p bbb --bin bbb',
        // The builder may redirect target-dir (e.g. via CARGO_HOME config), so
        // ask cargo where the artifact actually lives instead of assuming.
        `cargo +nightly metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\\([^"]*\\)".*/\\1/p'`
      ].join('\n'),
      [b_code, b_out, b_err] = await sshRun(builder, build_script)
    if (b_code !== 0) {
      throw [
        ERR_BUILD,
        builder.name,
        target || 'native',
        b_code,
        b_err || b_out
      ]
    }
    const target_dir = b_out.split(/\r?\n/).filter(Boolean).pop()
    if (!target_dir) {
      throw [ERR_BUILD, builder.name, 'target-dir', b_code, b_err || b_out]
    }
    await mkdir(CACHE_DIR, { recursive: true })
    const remote_art =
        target_dir.replace(/[\\/]+$/, '') +
        '/' +
        (target ? target + '/' : '') +
        'release/' +
        bin_name,
      pull_cmd =
        'ssh ' +
        SSH_OPT_STR +
        ' ' +
        shQuote(builder.ssh) +
        ' ' +
        shQuote(
          'sh -c ' +
            shQuote(
              'export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH" && zstd -q -c ' +
                shQuote(remote_art)
            )
        ) +
        ' | zstd -d -q -c > ' +
        shQuote(cache_bin + '.tmp'),
      [p_code, p_out, p_err] = await spawnCmd(['bash', '-c', pull_cmd])
    if (p_code !== 0) {
      throw [
        ERR_BUILD,
        builder.name,
        'zstd pull ' + remote_art,
        p_code,
        p_err || p_out
      ]
    }
    await chmod(cache_bin + '.tmp', MODE_EXEC)
    await rename(cache_bin + '.tmp', cache_bin)
    return cache_bin
  },
  uploadFile = async (local_path, host, remote_path) => {
    const cmd =
      'zstd -q -c ' +
      shQuote(local_path) +
      ' | ssh ' +
      SSH_OPT_STR +
      ' ' +
      shQuote(host.ssh) +
      ' ' +
      shQuote(
        'sh -c ' +
          shQuote(
            'export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH" && zstd -d -q -c > ' +
              shQuote(remote_path)
          )
      )
    let last_res = [255, '', '']
    for (let attempt = 0; attempt < MAX_SSH_TRY; ++attempt) {
      last_res = await spawnCmd(['bash', '-c', cmd])
      if (last_res[0] === 0) return
      if (attempt + 1 < MAX_SSH_TRY) await Bun.sleep(500)
    }
    throw [
      ERR_DEPLOY,
      host.name,
      'upload ' + remote_path,
      last_res[0],
      last_res[2] || last_res[1]
    ]
  },
  installLocal = async (local_path) => {
    const dir = join(homedir(), '.local/bin'),
      dst = join(dir, 'bbb'),
      tmp = dst + '.new'
    await mkdir(dir, { recursive: true })
    await copyFile(local_path, tmp)
    await chmod(tmp, MODE_EXEC)
    await rename(tmp, dst)
    const [code, stdout] = await spawnCmd(['bbb', '--version'])
    if (code !== 0) {
      const [f_code, f_out, f_err] = await spawnCmd([dst, '--version'])
      if (f_code !== 0)
        throw [ERR_DEPLOY, 'local', '--version', f_code, f_err || f_out]
      return [dst + ' (PATH check needed)', f_out]
    }
    return [dst, stdout]
  },
  installRemoteUnix = async (host, local_path) => {
    const probe = await sshMust(
        host,
        'if mkdir -p /usr/local/bin 2>/dev/null && [ -w /usr/local/bin ]; then echo /usr/local/bin; else mkdir -p "$HOME/.local/bin" && echo "$HOME/.local/bin"; fi',
        'probe-dir'
      ),
      dst_dir = probe.split(/\r?\n/).pop().trim(),
      dst = posix.join(dst_dir, 'bbb'),
      tmp = dst + '.new'
    await uploadFile(local_path, host, tmp)
    await sshMust(
      host,
      'chmod +x ' +
        shQuote(tmp) +
        ' && mv -f ' +
        shQuote(tmp) +
        ' ' +
        shQuote(dst),
      'activate'
    )
    const [code, stdout, stderr] = await spawnCmd([
      ...sshArgLi(host.ssh),
      'bbb --version'
    ])
    if (code === 0) return [dst, stdout]
    const direct_ver = await sshMust(
      host,
      shQuote(dst) + ' --version',
      '--version'
    )
    return [dst + ' (warn: ' + (stderr || 'not in ssh PATH') + ')', direct_ver]
  },
  installRemoteWin = async (host, local_path) => {
    const dst = '/usr/local/bin/bbb.exe',
      tmp = dst + '.new',
      old = dst + '.old'
    await sshMust(host, 'mkdir -p /usr/local/bin', 'mkdir')
    await uploadFile(local_path, host, tmp)
    const activate_script = [
      'set -eu',
      'chmod +x ' + shQuote(tmp),
      'rm -f ' + shQuote(old),
      'if [ -e ' +
        shQuote(dst) +
        ' ]; then mv -f ' +
        shQuote(dst) +
        ' ' +
        shQuote(old) +
        '; fi',
      'mv -f ' + shQuote(tmp) + ' ' + shQuote(dst),
      'rm -f ' + shQuote(old) + ' 2>/dev/null || true',
      'if [ -d "$HOME/.cargo/bin" ]; then cp -f ' +
        shQuote(dst) +
        ' "$HOME/.cargo/bin/bbb.exe.new" && mv -f "$HOME/.cargo/bin/bbb.exe.new" "$HOME/.cargo/bin/bbb.exe"; fi'
    ].join('\n')
    await sshMust(host, activate_script, 'activate-win')
    const [code, stdout, stderr] = await spawnCmd([
      ...sshArgLi(host.ssh),
      'bbb --version'
    ])
    if (code === 0) return [dst, stdout]
    const direct_ver = await sshMust(host, dst + ' --version', '--version')
    return [dst + ' (warn: ' + (stderr || 'not in ssh PATH') + ')', direct_ver]
  },
  installHost = async (host, bin_path) => {
    if (host.is_local) return installLocal(bin_path)
    if (host.distro === 'windows') return installRemoteWin(host, bin_path)
    return installRemoteUnix(host, bin_path)
  },
  argsParse = (argv_li) => {
    const host_filter_li = []
    let do_build = true
    for (let i = 0; i < argv_li.length; ++i) {
      const arg = argv_li[i]
      if (arg === '--no-build') {
        do_build = false
      } else if (arg === '--strict') {
        continue
      } else if (arg === '--host') {
        const val = argv_li[++i]
        if (!val) throw [ERR_ARGS, 'missing value for --host']
        for (const item of val.split(',')) {
          const clean = item.trim()
          if (clean) host_filter_li.push(clean)
        }
      } else if (arg.startsWith('--host=')) {
        for (const item of arg.slice(7).split(',')) {
          const clean = item.trim()
          if (clean) host_filter_li.push(clean)
        }
      } else {
        throw [ERR_ARGS, 'unknown option: ' + arg]
      }
    }
    return { do_build, host_filter_li }
  },
  errMsg = (err) =>
    Array.isArray(err) ? err.join(' | ') : String(err?.message ?? err),
  deployAll = async (argv_li = Bun.argv.slice(2)) => {
    const { do_build, host_filter_li } = argsParse(argv_li),
      conf = await confLoad(),
      filter_set = host_filter_li.length ? new Set(host_filter_li) : null,
      target_host_li = filter_set
        ? conf.host_li.filter((h) => filter_set.has(h.name))
        : conf.host_li
    if (!target_host_li.length) {
      throw [ERR_ARGS, 'no matching hosts in ~/.config/action/host.js']
    }

    const plan_li = target_host_li.map((host) => {
        const target = hostTargetResolve(host),
          builder = builderResolve(host, target, conf),
          key = builder.name + '|' + target
        return { host, target, builder, key }
      }),
      local_host =
        conf.host_map.get('local') ?? target_host_li.find((h) => h.is_local),
      build_group_map = new Map()

    for (const plan of plan_li) {
      if (!build_group_map.has(plan.key)) {
        build_group_map.set(plan.key, {
          builder: plan.builder,
          target: plan.target,
          plan_li: []
        })
      }
      build_group_map.get(plan.key).plan_li.push(plan)
    }

    const art_map = new Map(),
      build_err_map = new Map(),
      builder_queue_map = new Map()

    for (const [key, group] of build_group_map) {
      const bname = group.builder.name
      if (!builder_queue_map.has(bname)) builder_queue_map.set(bname, [])
      builder_queue_map.get(bname).push([key, group])
    }

    await Promise.allSettled(
      [...builder_queue_map.values()].map(async (group_li) => {
        for (const [key, group] of group_li) {
          const { builder, target } = group
          try {
            if (!do_build) {
              const p = builder.is_local
                ? localArtifactPath(target)
                : join(
                    CACHE_DIR,
                    builder.name +
                      '_' +
                      (target || 'native') +
                      '_' +
                      hostBinName(target)
                  )
              art_map.set(key, p)
              continue
            }
            const bin_path = builder.is_local
              ? await buildLocal(local_host ?? builder, target)
              : await buildRemote(builder, target)
            art_map.set(key, bin_path)
          } catch (err) {
            const msg = errMsg(err)
            console.error('[build:err] ' + key + ': ' + msg)
            build_err_map.set(key, msg)
          }
        }
      })
    )

    const settled_li = await Promise.allSettled(
        plan_li.map(async (plan) => {
          const { host, target, key } = plan
          if (build_err_map.has(key)) {
            throw build_err_map.get(key)
          }
          const bin_path = art_map.get(key),
            [dst, ver] = await installHost(host, bin_path)
          return { name: host.name, target: target || 'native', dst, ver }
        })
      ),
      ok_li = [],
      fail_li = []

    settled_li.forEach((res, idx) => {
      const { host, target } = plan_li[idx]
      if (res.status === 'fulfilled') {
        const { name, dst, ver } = res.value
        console.log(
          '[ok] ' +
            name +
            ' (' +
            (target || 'native') +
            ') -> ' +
            dst +
            ' [' +
            ver +
            ']'
        )
        ok_li.push(res.value)
      } else {
        const msg = errMsg(res.reason)
        console.error(
          '[fail] ' + host.name + ' (' + (target || 'native') + '): ' + msg
        )
        fail_li.push({ name: host.name, target: target || 'native', msg })
      }
    })

    console.log(
      'deploy summary: ' + ok_li.length + ' ok, ' + fail_li.length + ' failed'
    )
    if (ok_li.length === 0) {
      throw [ERR_DEPLOY, 'all target hosts failed']
    }
    return { ok_li, fail_li }
  }

if (import.meta.main) {
  const { fail_li } = await deployAll()
  if (fail_li.length > 0 && Bun.argv.includes('--strict')) {
    process.exit(ERR_DEPLOY)
  }
}

export default deployAll
