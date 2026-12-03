#!/usr/bin/env -S bun

import { join } from 'node:path'
import read from '@1-/read'
import svgUp from '@i18n.site/s3up/svg.js'
import {
  svgUrlExtract,
  textReadQuiet
} from '@i18n.site/rs.action/util/benchMd.js'

const DATA_PATH = join(import.meta.dirname, 'data/local.json'),
  OVERVIEW_PATH = join(import.meta.dirname, '../i18n/zh/bench/overview.md'),
  SVG_ALT = 'mpath-hio 端到端流吞吐与 RTT 竞品对比',
  UPLOAD_TIMEOUT_MS = 30_000,
  loadData = async () => JSON.parse(await read(DATA_PATH)),
  niceCeil = (v) => {
    if (v <= 0) return 100
    const p = 10 ** Math.floor(Math.log10(v)),
      n = v / p
    if (n <= 1.2) return 1.2 * p
    if (n <= 2) return 2 * p
    if (n <= 5) return 5 * p
    return 10 * p
  },
  fmt = (v, digits = 1) => Number(v).toFixed(digits),
  svgRender = (data) => {
    const { stream_li, rtt_li } = data,
      w = 960,
      h = 440,
      pad_l = 84,
      pad_r = 40,
      pad_t = 80,
      pad_b = 72,
      mid = w / 2,
      plot_w = mid - pad_l - 28,
      plot_h = h - pad_t - pad_b,
      max_stream = Math.max(...stream_li.map((r) => r.mib_s)),
      y_max_stream = niceCeil(max_stream * 1.18),
      max_rtt = Math.max(...rtt_li.flatMap((r) => [r.p50_us, r.p95_us])),
      y_max_rtt = niceCeil(max_rtt * 1.18),
      ticks = 4,
      color = {
        mpath: '#059669',
        tcp: '#2563eb',
        quinn: '#dc2626'
      },
      part_li = [
        `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">`,
        `<rect width="${w}" height="${h}" fill="#ffffff"/>`,
        `<text x="${pad_l}" y="34" fill="#0f172a" font-size="18" font-weight="700" font-family="system-ui,-apple-system,sans-serif">End-to-End Stream Throughput vs Round-Trip Time</text>`,
        `<text x="${pad_l}" y="54" fill="#475569" font-size="13" font-family="system-ui,-apple-system,sans-serif">Local Loopback: mpath / TCP / quinn</text>`,
        `<rect x="${w - 226}" y="20" width="14" height="14" rx="2" fill="${color.mpath}"/>`,
        `<text x="${w - 206}" y="32" fill="#0f172a" font-size="12" font-family="system-ui,-apple-system,sans-serif">mpath</text>`,
        `<rect x="${w - 150}" y="20" width="14" height="14" rx="2" fill="${color.tcp}"/>`,
        `<text x="${w - 130}" y="32" fill="#0f172a" font-size="12" font-family="system-ui,-apple-system,sans-serif">tcp</text>`,
        `<rect x="${w - 76}" y="20" width="14" height="14" rx="2" fill="${color.quinn}"/>`,
        `<text x="${w - 56}" y="32" fill="#0f172a" font-size="12" font-family="system-ui,-apple-system,sans-serif">quinn</text>`
      ]

    // Left panel: stream throughput
    const panel_l_l = pad_l,
      panel_l_r = mid - 28,
      bar_w = 56,
      bar_gap = 28,
      total_stream_w =
        stream_li.length * bar_w + (stream_li.length - 1) * bar_gap,
      start_x_stream = panel_l_l + (plot_w - total_stream_w) / 2

    part_li.push(
      `<text x="${panel_l_l + plot_w / 2}" y="76" text-anchor="middle" fill="#0f172a" font-size="14" font-weight="600" font-family="system-ui,-apple-system,sans-serif">Stream Throughput</text>`,
      `<text x="${panel_l_l + plot_w / 2}" y="94" text-anchor="middle" fill="#475569" font-size="12" font-family="system-ui,-apple-system,sans-serif">MiB/s (Higher Is Better)</text>`
    )

    for (let i = 0; i <= ticks; i += 1) {
      const val = (y_max_stream * i) / ticks,
        y = pad_t + plot_h - (plot_h * i) / ticks
      part_li.push(
        `<text x="${panel_l_l - 10}" y="${fmt(y + 4, 1)}" text-anchor="end" fill="#475569" font-size="12" font-family="system-ui,-apple-system,sans-serif">${Math.round(val)}</text>`
      )
    }
    part_li.push(
      `<line x1="${panel_l_l}" y1="${pad_t + plot_h}" x2="${panel_l_r}" y2="${pad_t + plot_h}" stroke="#cbd5e1" stroke-width="1"/>`
    )

    stream_li.forEach((r, idx) => {
      const x = start_x_stream + idx * (bar_w + bar_gap),
        h_bar = (r.mib_s / y_max_stream) * plot_h,
        y = pad_t + plot_h - h_bar,
        c = color[r.name] || '#64748b'
      part_li.push(
        `<rect x="${fmt(x, 1)}" y="${fmt(y, 1)}" width="${bar_w}" height="${fmt(h_bar, 1)}" rx="3" fill="${c}"/>`,
        `<text x="${fmt(x + bar_w / 2, 1)}" y="${fmt(y - 8, 1)}" text-anchor="middle" fill="${c}" font-size="12" font-weight="600" font-family="system-ui,-apple-system,sans-serif">${fmt(r.mib_s, 1)}</text>`,
        `<text x="${fmt(x + bar_w / 2, 1)}" y="${pad_t + plot_h + 22}" text-anchor="middle" fill="#0f172a" font-size="13" font-weight="600" font-family="system-ui,-apple-system,sans-serif">${r.name}</text>`
      )
    })

    // Right panel: RTT P50/P95
    const panel_r_l = mid + 28,
      panel_r_r = w - pad_r,
      bar_w2 = 24,
      inner_gap = 4,
      group_gap = 40,
      total_rtt_w =
        rtt_li.length * (2 * bar_w2 + inner_gap) +
        (rtt_li.length - 1) * group_gap,
      start_x_rtt = panel_r_l + (plot_w - total_rtt_w) / 2

    part_li.push(
      `<text x="${panel_r_l + plot_w / 2}" y="76" text-anchor="middle" fill="#0f172a" font-size="14" font-weight="600" font-family="system-ui,-apple-system,sans-serif">Round-Trip Time</text>`,
      `<text x="${panel_r_l + plot_w / 2}" y="94" text-anchor="middle" fill="#475569" font-size="12" font-family="system-ui,-apple-system,sans-serif">P50 / P95 µs (Lower Is Better)</text>`
    )

    for (let i = 0; i <= ticks; i += 1) {
      const val = (y_max_rtt * i) / ticks,
        y = pad_t + plot_h - (plot_h * i) / ticks
      part_li.push(
        `<text x="${panel_r_l - 10}" y="${fmt(y + 4, 1)}" text-anchor="end" fill="#475569" font-size="12" font-family="system-ui,-apple-system,sans-serif">${Math.round(val)}</text>`
      )
    }
    part_li.push(
      `<line x1="${panel_r_l}" y1="${pad_t + plot_h}" x2="${panel_r_r}" y2="${pad_t + plot_h}" stroke="#cbd5e1" stroke-width="1"/>`
    )

    rtt_li.forEach((r, idx) => {
      const gx = start_x_rtt + idx * (2 * bar_w2 + inner_gap + group_gap),
        h_p50 = (r.p50_us / y_max_rtt) * plot_h,
        h_p95 = (r.p95_us / y_max_rtt) * plot_h,
        y_p50 = pad_t + plot_h - h_p50,
        y_p95 = pad_t + plot_h - h_p95,
        c = color[r.name] || '#64748b'
      part_li.push(
        `<rect x="${fmt(gx, 1)}" y="${fmt(y_p50, 1)}" width="${bar_w2}" height="${fmt(h_p50, 1)}" rx="2" fill="${c}"/>`,
        `<text x="${fmt(gx + bar_w2 / 2, 1)}" y="${fmt(y_p50 - 6, 1)}" text-anchor="middle" fill="${c}" font-size="11" font-weight="600" font-family="system-ui,-apple-system,sans-serif">${fmt(r.p50_us, 0)}</text>`,
        `<rect x="${fmt(gx + bar_w2 + inner_gap, 1)}" y="${fmt(y_p95, 1)}" width="${bar_w2}" height="${fmt(h_p95, 1)}" rx="2" fill="${c}" fill-opacity="0.55"/>`,
        `<text x="${fmt(gx + bar_w2 + inner_gap + bar_w2 / 2, 1)}" y="${fmt(y_p95 - 6, 1)}" text-anchor="middle" fill="${c}" font-size="11" font-weight="600" font-family="system-ui,-apple-system,sans-serif">${fmt(r.p95_us, 0)}</text>`,
        `<text x="${fmt(gx + bar_w2 + inner_gap / 2, 1)}" y="${pad_t + plot_h + 22}" text-anchor="middle" fill="#0f172a" font-size="13" font-weight="600" font-family="system-ui,-apple-system,sans-serif">${r.name}</text>`
      )
    })

    part_li.push(
      `<rect x="${panel_r_l + plot_w - 82}" y="${pad_t + 8}" width="12" height="12" rx="2" fill="#334155"/>`,
      `<text x="${panel_r_l + plot_w - 66}" y="${pad_t + 18}" fill="#334155" font-size="11" font-family="system-ui,-apple-system,sans-serif">P50</text>`,
      `<rect x="${panel_r_l + plot_w - 82}" y="${pad_t + 26}" width="12" height="12" rx="2" fill="#334155" fill-opacity="0.55"/>`,
      `<text x="${panel_r_l + plot_w - 66}" y="${pad_t + 36}" fill="#334155" font-size="11" font-family="system-ui,-apple-system,sans-serif">P95</text>`
    )

    part_li.push('</svg>')
    return part_li.join('')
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
    ]),
  main = async () => {
    const offline = process.argv.includes('--offline'),
      data = await loadData()
    let url
    if (offline) {
      const existing = await textReadQuiet(OVERVIEW_PATH)
      url = svgUrlExtract(existing, SVG_ALT)
      if (!url) throw new Error('no existing svg url found in overview.md')
    } else {
      const svg_text = svgRender(data)
      url = await uploadWithTimeout(svg_text)
    }
    console.log(url)
  }

main().catch((err) => {
  console.error(err)
  process.exit(1)
})
