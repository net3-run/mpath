import { basename } from 'path'
import {
  CLEAN_KEEP,
  CLEAN_WIPE,
  ERR_EXEC,
  ERR_TIMEOUT,
  fileSha256,
  hostMust,
  hostMustStream,
  hostProcKill,
  hostRun,
  rsyncDaemonStart,
  rsyncDaemonStop,
  serveStart,
  serveStop,
  shQuote,
  shaAssert,
  treeSha256
} from './hostExec.js'
import { KIND_DIR, KIND_FILE, KIND_INC, SCENARIO_LI } from './scenario.js'

const jsonLastParse = (txt) => {
    const line_li = txt
        .split('\n')
        .map((line) => line.trim())
        .filter((line) => line.startsWith('{')),
      last = line_li[line_li.length - 1]
    return last ? JSON.parse(last) : {}
  },
  logRead = async (host, log_path) => {
    const [, log_out, log_err] = await hostRun(
      host,
      'cat ' + shQuote(log_path) + ' 2>/dev/null || true',
      10000
    ).catch(() => [0, '', ''])
    return log_out || log_err
  },
  net3CmdExec = async (
    cli_host,
    srv_host,
    cmd,
    timeout_ms,
    label,
    pkill_pat
  ) => {
    const srv_root = srv_host.work_root
    let wall_s = 0,
      tele = {}
    try {
      const t0 = performance.now(),
        out = await hostMustStream(cli_host, cmd, timeout_ms, label, 65000)
      wall_s = Number(((performance.now() - t0) / 1000).toFixed(3))
      tele = jsonLastParse(out)
      await Bun.sleep(150)
    } catch (err) {
      const srv_log = await logRead(srv_host, srv_root + '/srv.log')
      throw Array.isArray(err)
        ? [...err, srv_log]
        : [ERR_EXEC, label, String(err), srv_log]
    } finally {
      // Always reclaim the client push/pull and the remote server, including
      // timeout and exec-error paths.
      await hostProcKill(cli_host, pkill_pat)
      await serveStop(srv_host, srv_root)
    }
    return { wall_s, ...tele }
  },
  net3Push = async (
    src_host,
    dst_host,
    conf,
    src_path,
    dst_dir,
    expected_sha,
    kind,
    cc,
    clean_mode
  ) => {
    const { udp_port, udp_ports, timeout_ms } = conf,
      { id: src_id, work_root: src_root } = src_host,
      { id: dst_id, ip, work_root: dst_root } = dst_host,
      label = 'msync ' + src_id + '->' + dst_id + ' ' + basename(src_path),
      cmd =
        shQuote(src_root + '/bin/msync') +
        ' push --insecure-dev-secret ' +
        shQuote(src_path) +
        ' ' +
        shQuote(ip + ':' + udp_port) +
        ' --ports ' +
        udp_ports +
        ' --cc ' +
        cc +
        ' --no-gitignore --progress --stall-timeout 60 --json'
    await serveStart(
      dst_host,
      dst_root,
      dst_dir,
      udp_port,
      udp_ports,
      cc,
      clean_mode
    )
    const tele = await net3CmdExec(
        src_host,
        dst_host,
        cmd,
        timeout_ms,
        label,
        '[m]sync push.*' + ip + ':' + udp_port
      ),
      got =
        kind === KIND_DIR
          ? await treeSha256(dst_host, dst_dir)
          : await fileSha256(dst_host, dst_dir + '/' + basename(src_path))
    shaAssert(label, expected_sha, got)
    return tele
  },
  net3Inc = async (
    src_host,
    dst_host,
    conf,
    base_sha,
    base_name,
    new_name,
    tag,
    expected_sha,
    cc
  ) => {
    const src_root = src_host.work_root,
      dst_root = dst_host.work_root,
      corpus_dir = src_root + '/corpus',
      src_work = src_root + '/inc_n3/' + tag,
      inc_file = src_work + '/inc.tar',
      dst_dir = dst_root + '/n3_dst/' + tag + '/' + tag + '_' + new_name
    await hostMust(
      src_host,
      'rm -rf ' +
        shQuote(src_work) +
        ' && mkdir -p ' +
        shQuote(src_work) +
        ' && cp ' +
        shQuote(corpus_dir + '/' + base_name) +
        ' ' +
        shQuote(inc_file)
    )
    await net3Push(
      src_host,
      dst_host,
      conf,
      inc_file,
      dst_dir,
      base_sha,
      KIND_FILE,
      cc,
      CLEAN_WIPE
    )
    await hostMust(
      src_host,
      'cp ' +
        shQuote(corpus_dir + '/' + new_name) +
        ' ' +
        shQuote(inc_file) +
        ' && touch ' +
        shQuote(inc_file)
    )
    const tele = await net3Push(
      src_host,
      dst_host,
      conf,
      inc_file,
      dst_dir,
      expected_sha,
      KIND_FILE,
      cc,
      CLEAN_KEEP
    )
    await hostRun(src_host, 'rm -rf ' + shQuote(src_work))
    return tele
  },
  rsyncTarget = (dst_host, conf, use_ssh, sub_dir) => {
    const { rsync_port } = conf,
      { ip, rsync_host, id, work_root } = dst_host
    if (use_ssh) {
      return [
        '-e ' + shQuote('ssh -o BatchMode=yes -o StrictHostKeyChecking=no'),
        (rsync_host || id) + ':' + work_root + '/r_dst/' + sub_dir + '/'
      ]
    }
    return ['', 'rsync://' + ip + ':' + rsync_port + '/bench/' + sub_dir + '/']
  },
  rsyncExec = async ({
    src_host,
    dst_host,
    conf,
    src_arg,
    sub_dir,
    flags,
    use_ssh,
    src_work,
    dst_dir,
    label
  }) => {
    const { rsync_timeout_ms } = conf,
      [ssh_opt, remote] = rsyncTarget(dst_host, conf, use_ssh, sub_dir),
      cmd =
        'rsync ' +
        flags +
        (use_ssh ? '' : ' --contimeout=10') +
        (ssh_opt ? ' ' + ssh_opt : '') +
        ' ' +
        src_arg +
        ' ' +
        shQuote(remote),
      t0 = performance.now()
    try {
      await hostMust(src_host, cmd, rsync_timeout_ms)
    } catch (err) {
      const clean_src =
        'pkill -f ' +
        shQuote('[r]sync.*' + sub_dir) +
        ' 2>/dev/null || true' +
        (src_work ? '; rm -rf ' + shQuote(src_work) : '')
      await hostRun(src_host, clean_src, 15000).catch(() => {})
      if (Array.isArray(err) && err[0] === ERR_TIMEOUT) {
        await hostRun(dst_host, 'rm -rf ' + shQuote(dst_dir), 15000).catch(
          () => {}
        )
        return { wall_s: null, timeout_s: Math.round(rsync_timeout_ms / 1000) }
      }
      if (!use_ssh) {
        const daemon_log = await logRead(
          dst_host,
          dst_host.work_root + '/rsyncd.log'
        )
        throw Array.isArray(err)
          ? [...err, daemon_log]
          : [ERR_EXEC, label, String(err), daemon_log]
      }
      throw err
    } finally {
      await hostProcKill(src_host, '[r]sync.*' + sub_dir)
    }
    return {
      wall_s: Number(((performance.now() - t0) / 1000).toFixed(3)),
      timeout_s: null
    }
  },
  rsyncPush = async (
    src_host,
    dst_host,
    conf,
    src_path,
    sub_dir,
    flags,
    use_ssh,
    expected_sha,
    kind
  ) => {
    const dst_dir = dst_host.work_root + '/r_dst/' + sub_dir,
      src_arg = kind === KIND_DIR ? shQuote(src_path + '/') : shQuote(src_path),
      label =
        'rsync ' +
        flags +
        ' ' +
        src_host.id +
        '->' +
        dst_host.id +
        ' ' +
        basename(src_path)
    await hostMust(
      dst_host,
      'rm -rf ' + shQuote(dst_dir) + ' && mkdir -p ' + shQuote(dst_dir)
    )
    const res = await rsyncExec({
      src_host,
      dst_host,
      conf,
      src_arg,
      sub_dir,
      flags,
      use_ssh,
      src_work: '',
      dst_dir,
      label
    })
    if (res.wall_s === null) {
      return res
    }
    const got =
      kind === KIND_DIR
        ? await treeSha256(dst_host, dst_dir)
        : await fileSha256(dst_host, dst_dir + '/' + basename(src_path))
    shaAssert(label, expected_sha, got)
    return res
  },
  rsyncInc = async (
    src_host,
    dst_host,
    conf,
    base_name,
    new_name,
    sub_dir,
    flags,
    use_ssh,
    expected_sha
  ) => {
    const src_root = src_host.work_root,
      dst_root = dst_host.work_root,
      src_corpus = src_root + '/corpus',
      dst_corpus = dst_root + '/corpus',
      src_work = src_root + '/inc_rs/' + sub_dir,
      inc_file = src_work + '/inc.tar',
      dst_dir = dst_root + '/r_dst/' + sub_dir,
      label =
        'rsync ' +
        flags +
        ' ' +
        src_host.id +
        '->' +
        dst_host.id +
        ' ' +
        new_name
    await hostMust(
      src_host,
      'rm -rf ' +
        shQuote(src_work) +
        ' && mkdir -p ' +
        shQuote(src_work) +
        ' && cp ' +
        shQuote(src_corpus + '/' + new_name) +
        ' ' +
        shQuote(inc_file) +
        ' && touch ' +
        shQuote(inc_file)
    )
    await hostMust(
      dst_host,
      'rm -rf ' +
        shQuote(dst_dir) +
        ' && mkdir -p ' +
        shQuote(dst_dir) +
        ' && cp ' +
        shQuote(dst_corpus + '/' + base_name) +
        ' ' +
        shQuote(dst_dir + '/inc.tar') +
        ' && touch -t 202501010000 ' +
        shQuote(dst_dir + '/inc.tar')
    )
    const res = await rsyncExec({
      src_host,
      dst_host,
      conf,
      src_arg: shQuote(inc_file),
      sub_dir,
      flags,
      use_ssh,
      src_work,
      dst_dir,
      label
    })
    if (res.wall_s === null) {
      return res
    }
    const got = await fileSha256(dst_host, dst_dir + '/inc.tar')
    shaAssert(label, expected_sha, got)
    await hostRun(src_host, 'rm -rf ' + shQuote(src_work))
    return res
  },
  rsyncStepFmt = ({ wall_s, timeout_s }) =>
    wall_s !== null ? wall_s + 's' : '>' + timeout_s + 's',
  pairRun = async (pair, conf, digest_map) => {
    const { src, dst, use_ssh_rsync } = pair,
      { host_map, rsync_port, cc_default } = conf,
      src_host = host_map[src],
      dst_host = host_map[dst],
      src_root = src_host.work_root,
      dst_root = dst_host.work_root,
      tag = src + '_' + dst,
      corpus_dir = src_root + '/corpus',
      scenario_map = {}
    if (!use_ssh_rsync) {
      await rsyncDaemonStart(
        dst_host,
        dst_root,
        dst_root + '/r_dst',
        rsync_port
      )
    }
    try {
      for (const { key, fname, kind, has_az } of SCENARIO_LI) {
        const expected_sha = digest_map[key],
          run_rs =
            kind === KIND_INC
              ? (suffix, flags) =>
                  rsyncInc(
                    src_host,
                    dst_host,
                    conf,
                    's2_comp.tar',
                    fname,
                    tag + '_' + key + suffix,
                    flags,
                    use_ssh_rsync,
                    expected_sha
                  )
              : (suffix, flags) =>
                  rsyncPush(
                    src_host,
                    dst_host,
                    conf,
                    corpus_dir + '/' + fname,
                    tag + '_' + key + suffix,
                    flags,
                    use_ssh_rsync,
                    expected_sha,
                    kind
                  ),
          n3 =
            kind === KIND_INC
              ? await net3Inc(
                  src_host,
                  dst_host,
                  conf,
                  digest_map.s2_tar,
                  's2_comp.tar',
                  fname,
                  tag,
                  expected_sha,
                  cc_default
                )
              : await net3Push(
                  src_host,
                  dst_host,
                  conf,
                  corpus_dir + '/' + fname,
                  dst_root + '/n3_dst/' + tag + '/' + key,
                  expected_sha,
                  kind,
                  cc_default,
                  CLEAN_WIPE
                ),
          ra = await run_rs('_a', '-a'),
          raz = has_az ? await run_rs('_az', '-az') : null
        scenario_map[key] = {
          msync: n3,
          rsync_a_s: ra.wall_s,
          rsync_a_timeout_s: ra.timeout_s,
          rsync_az_s: raz?.wall_s ?? null,
          rsync_az_timeout_s: raz?.timeout_s ?? null
        }
        console.log(
          '[step] ' +
            src +
            '->' +
            dst +
            ' ' +
            key +
            ' n3=' +
            n3.wall_s +
            's ra=' +
            rsyncStepFmt(ra)
        )
      }
    } catch (err) {
      if (err && typeof err === 'object') {
        err.scenarios = scenario_map
      }
      throw err
    } finally {
      // Reclaim both ends on success, failure and timeout before another pair
      // is scheduled onto either host.
      await hostProcKill(src_host, src_root + '/bin/[m]sync push')
      await hostProcKill(dst_host, dst_root + '/bin/[m]sync serve')
      if (!use_ssh_rsync) {
        await rsyncDaemonStop(dst_host, dst_root)
      }
      await hostRun(
        dst_host,
        'rm -rf ' +
          shQuote(dst_root + '/n3_dst/' + tag) +
          ' ' +
          shQuote(dst_root + '/r_dst')
      )
    }
    return {
      pair: src + '->' + dst,
      src,
      dst,
      rsync_mode: use_ssh_rsync ? 'ssh' : 'daemon',
      scenarios: scenario_map
    }
  },
  smoothCheck = async (src_host, dst_host, conf, expected_sha) => {
    const src_root = src_host.work_root,
      dst_dir =
        dst_host.work_root +
        '/n3_dst/smooth_' +
        src_host.id +
        '_' +
        dst_host.id,
      res = await net3Push(
        src_host,
        dst_host,
        conf,
        src_root + '/corpus/s1_incomp.tar.xz',
        dst_dir,
        expected_sha,
        KIND_FILE,
        'smooth',
        CLEAN_WIPE
      )
    await hostRun(dst_host, 'rm -rf ' + shQuote(dst_dir))
    return {
      pair: src_host.id + '->' + dst_host.id,
      ...res
    }
  },
  pullCheck = async (cli_host, srv_host, conf, expected_sha) => {
    const { udp_port, udp_ports, cc_default, timeout_ms } = conf,
      srv_root = srv_host.work_root,
      cli_root = cli_host.work_root,
      srv_dir = srv_root + '/pull_src',
      dst_dir = cli_root + '/pull_dst',
      label = 'msync pull ' + cli_host.id + '<-' + srv_host.id,
      cmd =
        shQuote(cli_root + '/bin/msync') +
        ' pull --insecure-dev-secret ' +
        shQuote(srv_host.ip + ':' + udp_port) +
        ' ' +
        shQuote(dst_dir) +
        ' --ports ' +
        udp_ports +
        ' --cc ' +
        cc_default +
        ' --no-gitignore --progress --stall-timeout 60 --json'
    await hostMust(
      srv_host,
      'rm -rf ' +
        shQuote(srv_dir) +
        ' && mkdir -p ' +
        shQuote(srv_dir) +
        ' && cp ' +
        shQuote(srv_root + '/corpus/s1_incomp.tar.xz') +
        ' ' +
        shQuote(srv_dir + '/s1_incomp.tar.xz')
    )
    await hostMust(
      cli_host,
      'rm -rf ' + shQuote(dst_dir) + ' && mkdir -p ' + shQuote(dst_dir)
    )
    await serveStart(
      srv_host,
      srv_root,
      srv_dir,
      udp_port,
      udp_ports,
      cc_default,
      CLEAN_KEEP
    )
    const tele = await net3CmdExec(
        cli_host,
        srv_host,
        cmd,
        timeout_ms,
        label,
        '[m]sync pull.*' + srv_host.ip + ':' + udp_port
      ),
      got = await fileSha256(cli_host, dst_dir + '/s1_incomp.tar.xz')
    shaAssert(label, expected_sha, got)
    await hostRun(srv_host, 'rm -rf ' + shQuote(srv_dir))
    await hostRun(cli_host, 'rm -rf ' + shQuote(dst_dir))
    return {
      pair: cli_host.id + '<-' + srv_host.id,
      ...tele
    }
  }

export { pairRun, pullCheck, smoothCheck }
