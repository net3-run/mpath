import { resolve } from 'path'
import read from '@1-/read'
import ntLoad from '@i18n.site/nt/load.js'

const BENCH_DIR = import.meta.dirname,
  REPO_ROOT = resolve(BENCH_DIR, '../..'),
  DEFAULT_CONF_PATH = resolve(BENCH_DIR, 'server.nt'),
  REASON_OUTBOUND_BLOCKED = 1,
  REASON_INBOUND_CLOSED = 2,
  REASON_RSYNC_CLOSED = 3,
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
    build_mode: raw.build_mode ?? '',
    work_root: raw.work_root || default_work_root,
    bin_path: resolve(REPO_ROOT, raw.bin ?? 'target/release/msync'),
    inbound_udp: asBool(raw.inbound_udp),
    inbound_rsync: asBool(raw.inbound_rsync),
    rsync_host: raw.rsync_host ?? '',
    outbound_block: new Set(asList(raw.outbound_block)),
    ssh_direct: new Set(asList(raw.ssh_direct))
  }),
  pairBlockedReason = (src, dst) => {
    const { id: dst_id, inbound_udp, inbound_rsync } = dst
    if (!inbound_udp) {
      return REASON_INBOUND_CLOSED
    }
    if (src.outbound_block.has(dst_id)) {
      return REASON_OUTBOUND_BLOCKED
    }
    if (!inbound_rsync && !src.ssh_direct.has(dst_id)) {
      return REASON_RSYNC_CLOSED
    }
    return 0
  },
  pairListBuild = (host_li, host_map) => {
    const pair_li = [],
      blocked_li = []
    for (const src of host_li) {
      const { id: src_id, ssh_direct } = src
      for (const dst of host_li) {
        const { id: dst_id } = dst
        if (src_id === dst_id) {
          continue
        }
        const reason = pairBlockedReason(src, dst)
        if (reason) {
          blocked_li.push({ src: src_id, dst: dst_id, reason })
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
      blocked_li,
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
      readme_path: resolve(
        REPO_ROOT,
        raw.readme_rel ?? 'msync/i18n/zh/README.md'
      ),
      overview_path: resolve(
        REPO_ROOT,
        raw.overview_rel ?? 'msync/i18n/zh/bench/overview.md'
      ),
      detail_path: resolve(
        REPO_ROOT,
        raw.detail_rel ?? 'msync/i18n/zh/bench/detail.md'
      ),
      host_li,
      host_map,
      pair_li,
      blocked_li
    }
  }

export default confLoad
