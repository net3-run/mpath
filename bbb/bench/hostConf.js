import { dirname, join } from 'node:path'
import { confLoad } from '@i18n.site/rs.action/conf/load.js'
import { confMerge, projectConfLoad } from '@i18n.site/rs.action/conf/merge.js'
import { routeLiResolve } from '@i18n.site/rs.action/conf/route.js'
import { SCENE_BENCH } from '@i18n.site/rs.action/const.js'

const PROBE_TIMEOUT_SEC = 5,
  sshOnline = async (ssh_host) => {
    const proc = Bun.spawn(
        [
          'ssh',
          '-n',
          '-o',
          'BatchMode=yes',
          '-o',
          'ControlMaster=no',
          '-o',
          'ControlPath=none',
          '-o',
          'ConnectTimeout=' + PROBE_TIMEOUT_SEC,
          ssh_host,
          'echo',
          'OK'
        ],
        { stdin: 'ignore', stdout: 'ignore', stderr: 'ignore' }
      ),
      code = await proc.exited
    return code === 0
  }

export const routeSelectResolve = async (
  bbb_dir,
  ws_root,
  host_li = [],
  probe_all = false
) => {
  const [global_conf, project_conf] = await Promise.all([
      confLoad(),
      projectConfLoad(ws_root, [dirname(join(bbb_dir, 'Cargo.toml'))])
    ]),
    conf = confMerge(global_conf, project_conf),
    route_li = routeLiResolve(conf, SCENE_BENCH, host_li, project_conf)

  if (!probe_all) {
    return route_li.map((r) => r.raw ?? r.run_host.name)
  }

  const ssh_set = new Set()
  for (const r of route_li) {
    if (!r.run_host.is_local && r.run_host.ssh) ssh_set.add(r.run_host.ssh)
    if (!r.build_host.is_local && r.build_host.ssh)
      ssh_set.add(r.build_host.ssh)
  }
  const probe_entry_li = await Promise.all(
      [...ssh_set].map(async (ssh_host) => [
        ssh_host,
        await sshOnline(ssh_host)
      ])
    ),
    online_map = new Map(probe_entry_li),
    keep_li = []

  for (const r of route_li) {
    const run_ok =
        r.run_host.is_local || online_map.get(r.run_host.ssh) === true,
      build_ok =
        r.build_host.is_local || online_map.get(r.build_host.ssh) === true
    if (run_ok && build_ok) {
      keep_li.push(r.raw ?? r.run_host.name)
    } else {
      console.log(
        '[skip] offline host route: ' +
          r.run_host.name +
          (build_ok ? '' : ' (build=' + r.build_host.name + ')')
      )
    }
  }
  return keep_li
}
