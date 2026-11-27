import { resolve } from 'path'
import read from '@1-/read'
import ntLoad from '@i18n.site/nt/load.js'

const BENCH_DIR = import.meta.dirname,
  REPO_ROOT = resolve(BENCH_DIR, '../..'),
  DEFAULT_CONF_PATH = resolve(BENCH_DIR, 'server.nt'),
  REASON_OUTBOUND_BLOCKED = 1,
  REASON_INBOUND_CLOSED = 2,
  asBool = (val) => val === '1' || val === 'true',
  asList = (val) => (Array.isArray(val) ? val : []),
  asNum = (val, fallback) => {
    const n = Number(val)
    return Number.isFinite(n) && n > 0 ? n : fallback
  },
  hostParse = (id, raw, default_work_root) => ({
    id,
    ssh: raw.ssh ?? '',
    ip: raw.ip ?? '',
    arch: raw.arch ?? '',
    target: raw.target ?? '',
    work_root: raw.work_root || default_work_root,
    bin_path: resolve(REPO_ROOT, raw.bin ?? 'target/release/msync'),
    inbound_udp: asBool(raw.inbound_udp),
    inbound_rsync: asBool(raw.inbound_rsync),
    rsync_host: raw.rsync_host ?? '',
    outbound_block: new Set(asList(raw.outbound_block)),
    ssh_direct: new Set(asList(raw.ssh_direct))
  }),
  pairListBuild = (host_li, host_map) => {
    const pair_li = []
    for (const src of host_li) {
      const { id: src_id, outbound_block, ssh_direct } = src
      for (const dst of host_li) {
        const { id: dst_id, inbound_udp } = dst
        if (src_id === dst_id || !inbound_udp || outbound_block.has(dst_id)) {
          continue
        }
        pair_li.push({
          src: src_id,
          dst: dst_id,
          use_ssh_rsync: ssh_direct.has(dst_id)
        })
      }
    }
    return {
      pair_li,
      blocked_li: host_li.flatMap(({ id: src_id, outbound_block }) =>
        host_li
          .filter(
            ({ id: dst_id, inbound_udp }) =>
              src_id !== dst_id && (!inbound_udp || outbound_block.has(dst_id))
          )
          .map(({ id: dst_id, inbound_udp }) => ({
            src: src_id,
            dst: dst_id,
            reason: inbound_udp ? REASON_OUTBOUND_BLOCKED : REASON_INBOUND_CLOSED
          }))
      ),
      host_map
    }
  },
  confLoad = async (conf_path = DEFAULT_CONF_PATH) => {
    const txt = await read(conf_path),
      raw = ntLoad(txt) ?? {},
      raw_host = raw.host ?? {},
      default_work_root = raw.work_root ?? '/tmp/msync-bench',
      host_li = Object.entries(raw_host).map(([id, item]) =>
        hostParse(id, item, default_work_root)
      ),
      host_map = Object.fromEntries(host_li.map((item) => [item.id, item])),
      { pair_li, blocked_li } = pairListBuild(host_li, host_map)
    return {
      bench_dir: BENCH_DIR,
      repo_root: REPO_ROOT,
      work_root: default_work_root,
      udp_port: asNum(raw.udp_port, 60000),
      udp_ports: asNum(raw.udp_ports, 4),
      rsync_port: asNum(raw.rsync_port, 60050),
      cc_default: raw.cc_default ?? 'highspeed',
      timeout_ms: asNum(raw.timeout_ms, 180000),
      rsync_timeout_ms: asNum(raw.rsync_timeout_ms, 30000),
      svg_alt: raw.svg_alt ?? 'msync 多主机公网传输性能对比',
      readme_path: resolve(REPO_ROOT, raw.readme_rel ?? 'msync/i18n/zh/README.md'),
      host_li,
      host_map,
      pair_li,
      blocked_li
    }
  }

export default confLoad
