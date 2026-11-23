#!/usr/bin/env -S bun
import confLoad from './confLoad.js'
import { hostRun, shQuote } from './hostExec.js'

const ERR_CLEAN = 4,
  hostClean = async (host, work_root) => {
    const { id } = host,
      proc_pat = work_root + '/bin/[m]sync',
      rs_pat = '[r]sync.*rsyncd\\.conf',
      kill_script = [
        'pkill -f ' + shQuote(proc_pat) + ' 2>/dev/null || true',
        'pkill -f ' + shQuote(rs_pat) + ' 2>/dev/null || true',
        'kill $(cat ' + shQuote(work_root + '/rsyncd.pid') + ' 2>/dev/null) 2>/dev/null || true',
        'i=0',
        'while [ "$i" -lt 10 ]; do',
        '  if ! pgrep -f ' +
          shQuote(proc_pat) +
          ' >/dev/null && ! pgrep -f ' +
          shQuote(rs_pat) +
          ' >/dev/null; then',
        '    break',
        '  fi',
        '  sleep 0.1',
        '  i=$((i + 1))',
        'done',
        'rm -rf ' + shQuote(work_root) + ' /tmp/msync-bench-* 2>/dev/null || true'
      ].join('\n')
    await hostRun(host, kill_script, 30000)
    const [rc, out] = await hostRun(
      host,
      'test ! -e ' +
        shQuote(work_root) +
        ' && ! pgrep -f ' +
        shQuote(proc_pat) +
        ' >/dev/null && ! pgrep -f ' +
        shQuote(rs_pat) +
        ' >/dev/null && echo CLEAN_OK',
      15000
    )
    if (rc !== 0 || out !== 'CLEAN_OK') {
      throw [ERR_CLEAN, id, out]
    }
    console.log('[clean] ' + id + ' ok')
  },
  allClean = async (conf) => {
    const { host_li, work_root } = conf
    await Promise.all(host_li.map((host) => hostClean(host, work_root)))
  }

if (import.meta.main) {
  const conf = await confLoad()
  await allClean(conf)
}

export default allClean
