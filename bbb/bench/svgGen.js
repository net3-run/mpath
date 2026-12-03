import {
  geomean,
  svgUrlExtract,
  textReadQuiet
} from '@i18n.site/rs.action/util/benchMd.js'
import svgUp from '@i18n.site/s3up/svg.js'

export const SVG_ALT = 'bbb 混淆加速与多主机实机性能对比'

const UPLOAD_TIMEOUT_MS = 30_000,
  SIZE_LI = [64, 512, 1400],
  summaryCompute = (host_data_li) => {
    const obfs_geom_li = [],
      term_geom = {
        vt_parse_mib_s: geomean(
          host_data_li.map(([, d]) => d.term.vt_parse_mib_s)
        ),
        vt_parse_us: geomean(host_data_li.map(([, d]) => d.term.vt_parse_us)),
        diff_us: geomean(host_data_li.map(([, d]) => d.term.diff_us)),
        render_ansi_us: geomean(
          host_data_li.map(([, d]) => d.term.render_ansi_us)
        ),
        predict_ns: geomean(host_data_li.map(([, d]) => d.term.predict_ns))
      },
      mux_geom = {
        mux_kpps: geomean(host_data_li.map(([, d]) => d.mux.mux_kpps)),
        mux_us_per_pkt: geomean(
          host_data_li.map(([, d]) => d.mux.mux_us_per_pkt)
        ),
        rtt_p50_us: geomean(host_data_li.map(([, d]) => d.mux.rtt_p50_us)),
        rtt_p95_us: geomean(host_data_li.map(([, d]) => d.mux.rtt_p95_us)),
        roam_switch_us: geomean(
          host_data_li.map(([, d]) => d.mux.roam_switch_us)
        )
      }

    for (const sz of SIZE_LI) {
      const obfs_mib_li = [],
        aead_mib_li = [],
        obfs_ns_li = [],
        aead_ns_li = []
      for (const [, d] of host_data_li) {
        const row = d.obfs.find((r) => r.size === sz)
        if (!row) continue
        obfs_mib_li.push(row.obfs_mib_s)
        aead_mib_li.push(row.aead_mib_s)
        obfs_ns_li.push(row.obfs_ns)
        aead_ns_li.push(row.aead_ns)
      }
      const gm_obfs_mib = geomean(obfs_mib_li),
        gm_aead_mib = geomean(aead_mib_li),
        gm_obfs_ns = geomean(obfs_ns_li),
        gm_aead_ns = geomean(aead_ns_li)
      obfs_geom_li.push({
        size: sz,
        obfs_mib_s: gm_obfs_mib,
        aead_mib_s: gm_aead_mib,
        obfs_ns: gm_obfs_ns,
        aead_ns: gm_aead_ns,
        speedup: gm_aead_mib > 0 ? gm_obfs_mib / gm_aead_mib : 0
      })
    }
    return { obfs_geom_li, term_geom, mux_geom }
  },
  niceCeil = (v) => {
    if (v <= 0) return 100
    const p = Math.pow(10, Math.floor(Math.log10(v))),
      n = v / p
    if (n <= 1.2) return 1.2 * p
    if (n <= 2) return 2 * p
    if (n <= 5) return 5 * p
    return 10 * p
  },
  svgRender = (summary, host_cnt) => {
    const { obfs_geom_li } = summary,
      w = 960,
      h = 440,
      pad_l = 84,
      pad_r = 40,
      pad_t = 92,
      pad_b = 76,
      plot_w = w - pad_l - pad_r,
      plot_h = h - pad_t - pad_b,
      max_v = Math.max(
        1,
        ...obfs_geom_li.flatMap((r) => [r.obfs_mib_s, r.aead_mib_s])
      ),
      y_max = niceCeil(max_v * 1.18),
      grp_w = plot_w / obfs_geom_li.length,
      bar_w = 56,
      gap = 16,
      ticks = 4,
      parts = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="' +
          w +
          '" height="' +
          h +
          '" viewBox="0 0 ' +
          w +
          ' ' +
          h +
          '">',
        '<rect width="' + w + '" height="' + h + '" fill="#ffffff"/>',
        '<text x="' +
          pad_l +
          '" y="36" fill="#0f172a" font-size="20" font-weight="700" font-family="system-ui,-apple-system,sans-serif">mpath-obfs (ihash) vs AES-128-GCM Seal+Open Throughput</text>',
        '<text x="' +
          pad_l +
          '" y="58" fill="#475569" font-size="13" font-family="system-ui,-apple-system,sans-serif">Geometric Mean Across ' +
          host_cnt +
          ' Hosts (MiB/s, Higher Is Better)</text>',
        '<rect x="' +
          (w - 310) +
          '" y="22" width="14" height="14" rx="2" fill="#059669"/>',
        '<text x="' +
          (w - 290) +
          '" y="34" fill="#0f172a" font-size="13" font-family="system-ui,-apple-system,sans-serif">mpath-obfs</text>',
        '<rect x="' +
          (w - 190) +
          '" y="22" width="14" height="14" rx="2" fill="#64748b"/>',
        '<text x="' +
          (w - 170) +
          '" y="34" fill="#0f172a" font-size="13" font-family="system-ui,-apple-system,sans-serif">AES-128-GCM</text>'
      ]

    for (let i = 0; i <= ticks; i += 1) {
      const val = (y_max * i) / ticks,
        y = (pad_t + plot_h - (plot_h * i) / ticks).toFixed(1)
      parts.push(
        '<line x1="' +
          pad_l +
          '" y1="' +
          y +
          '" x2="' +
          (w - pad_r) +
          '" y2="' +
          y +
          '" stroke="#e2e8f0" stroke-width="1"/>',
        '<text x="' +
          (pad_l - 10) +
          '" y="' +
          (Number(y) + 4).toFixed(1) +
          '" text-anchor="end" fill="#475569" font-size="12" font-family="system-ui,-apple-system,sans-serif">' +
          Math.round(val) +
          '</text>'
      )
    }

    obfs_geom_li.forEach((row, idx) => {
      const cx = pad_l + grp_w * (idx + 0.5),
        x1 = cx - bar_w - gap / 2,
        x2 = cx + gap / 2,
        h1 = (row.obfs_mib_s / y_max) * plot_h,
        h2 = (row.aead_mib_s / y_max) * plot_h,
        y1 = pad_t + plot_h - h1,
        y2 = pad_t + plot_h - h2
      parts.push(
        '<rect x="' +
          x1.toFixed(1) +
          '" y="' +
          y1.toFixed(1) +
          '" width="' +
          bar_w +
          '" height="' +
          h1.toFixed(1) +
          '" rx="3" fill="#059669"/>',
        '<text x="' +
          (x1 + bar_w / 2).toFixed(1) +
          '" y="' +
          (y1 - 8).toFixed(1) +
          '" text-anchor="middle" fill="#065f46" font-size="12" font-weight="600" font-family="system-ui,-apple-system,sans-serif">' +
          Math.round(row.obfs_mib_s) +
          '</text>',
        '<rect x="' +
          x2.toFixed(1) +
          '" y="' +
          y2.toFixed(1) +
          '" width="' +
          bar_w +
          '" height="' +
          h2.toFixed(1) +
          '" rx="3" fill="#64748b"/>',
        '<text x="' +
          (x2 + bar_w / 2).toFixed(1) +
          '" y="' +
          (y2 - 8).toFixed(1) +
          '" text-anchor="middle" fill="#334155" font-size="12" font-weight="600" font-family="system-ui,-apple-system,sans-serif">' +
          Math.round(row.aead_mib_s) +
          '</text>',
        '<text x="' +
          cx.toFixed(1) +
          '" y="' +
          (pad_t + plot_h + 24).toFixed(1) +
          '" text-anchor="middle" fill="#0f172a" font-size="13" font-weight="600" font-family="system-ui,-apple-system,sans-serif">' +
          row.size +
          ' B (' +
          row.speedup.toFixed(2) +
          'x)</text>'
      )
    })

    parts.push('</svg>')
    return parts.join('')
  },
  uploadWithTimeout = async (svg_text) =>
    Promise.race([
      svgUp(svg_text),
      new Promise((_, reject) =>
        setTimeout(
          () => reject(new Error('s3 svg upload timeout')),
          UPLOAD_TIMEOUT_MS
        )
      )
    ])

export const chartBuild = async (
  overview_path,
  host_data_li,
  offline = false
) => {
  const summary = summaryCompute(host_data_li),
    svg_text = svgRender(summary, host_data_li.length)
  if (offline) {
    const existing = await textReadQuiet(overview_path),
      url = svgUrlExtract(existing, SVG_ALT)
    return [url, summary]
  }
  const url = await uploadWithTimeout(svg_text)
  return [url, summary]
}
