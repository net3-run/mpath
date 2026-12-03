import { resolve } from 'path'
import write from '@3-/write'
import {
  svgUrlExtract,
  textReadQuiet
} from '@i18n.site/rs.action/util/benchMd.js'
import { scenarioLabelMap } from './scenario.js'

const ERR_S3_PUT = 5,
  S3_PUT_TIMEOUT_MS = 30000,
  FALLBACK_SVG_URL =
    'https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg',
  meanGeom = (val_li) => {
    const pos_li = val_li.filter((v) => Number.isFinite(v) && v > 0)
    if (pos_li.length === 0) {
      return 0
    }
    let log_sum = 0
    for (const v of pos_li) {
      log_sum += Math.log(v)
    }
    return Math.exp(log_sum / pos_li.length)
  },
  summaryCompute = (pair_res_li, s3_file_cnt = 0) => {
    const label_map = scenarioLabelMap(s3_file_cnt),
      by_scenario = {}
    for (const [key, label] of Object.entries(label_map)) {
      const n3_li = [],
        ra_lb_li = [],
        raz_lb_li = []
      let timeout_a_cnt = 0,
        timeout_az_cnt = 0
      for (const { scenarios } of pair_res_li) {
        const row = scenarios[key]
        if (!row) {
          continue
        }
        const {
          msync,
          rsync_a_s,
          rsync_a_timeout_s,
          rsync_az_s,
          rsync_az_timeout_s
        } = row
        n3_li.push(msync.wall_s)
        if (rsync_a_s > 0) {
          ra_lb_li.push(rsync_a_s)
        } else if (rsync_a_timeout_s > 0) {
          ra_lb_li.push(rsync_a_timeout_s)
          timeout_a_cnt += 1
        }
        if (rsync_az_s > 0) {
          raz_lb_li.push(rsync_az_s)
        } else if (rsync_az_timeout_s > 0) {
          raz_lb_li.push(rsync_az_timeout_s)
          timeout_az_cnt += 1
        }
      }
      const gm_net3_s = meanGeom(n3_li),
        gm_rsync_a_s = meanGeom(ra_lb_li),
        gm_rsync_az_s = meanGeom(raz_lb_li)
      by_scenario[key] = {
        label,
        gm_net3_s,
        gm_rsync_a_s,
        timeout_a_cnt,
        gm_rsync_az_s,
        timeout_az_cnt,
        speedup_vs_a:
          gm_net3_s > 0 && gm_rsync_a_s > 0 ? gm_rsync_a_s / gm_net3_s : 0,
        speedup_vs_az:
          gm_net3_s > 0 && gm_rsync_az_s > 0 ? gm_rsync_az_s / gm_net3_s : 0
      }
    }
    return by_scenario
  },
  svgRender = (by_scenario, pair_cnt) => {
    const key_li = Object.keys(by_scenario),
      w = 1040,
      h = 480,
      pad_l = 78,
      pad_r = 36,
      pad_t = 92,
      pad_b = 76,
      plot_w = w - pad_l - pad_r,
      plot_h = h - pad_t - pad_b,
      max_v = Math.max(
        1,
        ...key_li.flatMap((k) => {
          const { gm_net3_s, gm_rsync_a_s, gm_rsync_az_s } = by_scenario[k]
          return [gm_net3_s, gm_rsync_a_s, gm_rsync_az_s]
        })
      ),
      y_max = Math.ceil(max_v * 1.15),
      grp_w = plot_w / key_li.length,
      bar_w = 28,
      gap = 8
    let body =
      '<svg xmlns="http://www.w3.org/2000/svg" width="' +
      w +
      '" height="' +
      h +
      '" viewBox="0 0 ' +
      w +
      ' ' +
      h +
      '">' +
      '<rect width="' +
      w +
      '" height="' +
      h +
      '" fill="#ffffff"/>' +
      '<text x="' +
      pad_l +
      '" y="38" font-family="ui-sans-serif,system-ui,-apple-system,sans-serif" font-size="20" font-weight="700" fill="#0f172a">msync vs rsync WAN Benchmark (' +
      pair_cnt +
      '-Pair Geometric Mean)</text>' +
      '<text x="' +
      pad_l +
      '" y="62" font-family="ui-sans-serif,system-ui,-apple-system,sans-serif" font-size="13" fill="#475569">Lower wall time (s) is better · + marks right-censored rsync timeout lower bound</text>' +
      '<rect x="' +
      (w - 390) +
      '" y="26" width="12" height="12" rx="3" fill="#2563eb"/>' +
      '<text x="' +
      (w - 372) +
      '" y="36" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12" fill="#334155">msync</text>' +
      '<rect x="' +
      (w - 286) +
      '" y="26" width="12" height="12" rx="3" fill="#64748b"/>' +
      '<text x="' +
      (w - 268) +
      '" y="36" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12" fill="#334155">rsync -a</text>' +
      '<rect x="' +
      (w - 186) +
      '" y="26" width="12" height="12" rx="3" fill="#cbd5e1"/>' +
      '<text x="' +
      (w - 168) +
      '" y="36" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12" fill="#334155">rsync -az</text>'
    for (let i = 0; i <= 4; ++i) {
      const val = (y_max * i) / 4,
        y = pad_t + plot_h - (plot_h * i) / 4
      body +=
        '<line x1="' +
        pad_l +
        '" y1="' +
        y.toFixed(1) +
        '" x2="' +
        (w - pad_r) +
        '" y2="' +
        y.toFixed(1) +
        '" stroke="#e2e8f0" stroke-width="1"/>' +
        '<text x="' +
        (pad_l - 10) +
        '" y="' +
        (y + 4).toFixed(1) +
        '" text-anchor="end" font-family="ui-sans-serif,system-ui,sans-serif" font-size="11" fill="#64748b">' +
        val.toFixed(1) +
        's</text>'
    }
    key_li.forEach((k, idx) => {
      const {
          label,
          gm_net3_s,
          gm_rsync_a_s,
          timeout_a_cnt,
          gm_rsync_az_s,
          timeout_az_cnt
        } = by_scenario[k],
        bar_li = [
          [gm_net3_s, '#2563eb', false],
          ...(gm_rsync_a_s > 0
            ? [[gm_rsync_a_s, '#64748b', timeout_a_cnt > 0]]
            : []),
          ...(gm_rsync_az_s > 0
            ? [[gm_rsync_az_s, '#cbd5e1', timeout_az_cnt > 0]]
            : [])
        ],
        total_w = bar_li.length * bar_w + (bar_li.length - 1) * gap,
        cx = pad_l + grp_w * (idx + 0.5),
        x0 = cx - total_w / 2
      bar_li.forEach(([val, fill, censored], bi) => {
        const bh = Math.max(2, (val / y_max) * plot_h),
          bx = x0 + bi * (bar_w + gap),
          by = pad_t + plot_h - bh
        body +=
          '<rect x="' +
          bx.toFixed(1) +
          '" y="' +
          by.toFixed(1) +
          '" width="' +
          bar_w +
          '" height="' +
          bh.toFixed(1) +
          '" rx="4" fill="' +
          fill +
          '"/>' +
          '<text x="' +
          (bx + bar_w / 2).toFixed(1) +
          '" y="' +
          (by - 6).toFixed(1) +
          '" text-anchor="middle" font-family="ui-sans-serif,system-ui,sans-serif" font-size="11" font-weight="600" fill="#1e293b">' +
          val.toFixed(2) +
          (censored ? '+' : '') +
          '</text>'
      })
      body +=
        '<text x="' +
        cx.toFixed(1) +
        '" y="' +
        (pad_t + plot_h + 24) +
        '" text-anchor="middle" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12" font-weight="600" fill="#0f172a">' +
        label +
        '</text>'
    })
    body += '</svg>'
    return body
  },
  // Workaround for @i18n.site/s3up@0.1.1 importing missing @i18n.site/ext_minify/error.js
  uploadViaS3 = async (svg_txt) => {
    const [
        { CACHE_CONTROL },
        { default: mimeByExt, MIME },
        { default: sha3b64 },
        { default: s3Sign },
        { default: urlExist },
        { default: svgMin },
        { default: confLoad }
      ] = await Promise.all([
        import('@1-/s3/const.js'),
        import('@1-/s3/mime.js'),
        import('@1-/s3/sha3b64.js'),
        import('@1-/s3/sign.js'),
        import('@1-/url_exist'),
        import('@i18n.site/ext_minify/svg.js'),
        import('@i18n.site/s3up/conf.js')
      ]),
      [raw_url, bucket, raw_host, id, sk, region = 'auto'] = await confLoad(),
      scheme = /^https?:\/\//i,
      baseUrl = (url) =>
        (scheme.test(url) ? url : 'https://' + url).replace(/\/+$/, ''),
      prefix = baseUrl(raw_url) + '/',
      s3_base = baseUrl(raw_host),
      s3_host = new URL(s3_base).host,
      buf = Buffer.from(svgMin(svg_txt)),
      key = sha3b64(buf),
      pub_url = prefix + key
    if (await urlExist(pub_url)) {
      return pub_url
    }
    const sign = s3Sign(id, sk, s3_host, bucket, region),
      res = await fetch(s3_base + '/' + bucket + '/' + key, {
        method: 'PUT',
        headers: await sign(
          buf,
          key,
          MIME.svg ?? mimeByExt('svg'),
          CACHE_CONTROL
        ),
        body: buf,
        signal: AbortSignal.timeout(S3_PUT_TIMEOUT_MS)
      })
    if (!res.ok) {
      throw [ERR_S3_PUT, res.status, await res.text()]
    }
    await res.body?.cancel()
    return pub_url
  },
  cachedUrlLoad = async (conf) => {
    for (const md_path of [conf.overview_path, conf.readme_path]) {
      if (!md_path) {
        continue
      }
      const txt = await textReadQuiet(md_path),
        url = txt ? svgUrlExtract(txt, conf.svg_alt) : ''
      if (url) {
        return url
      }
    }
    return FALLBACK_SVG_URL
  },
  chartBuild = async (conf, pair_res_li, s3_file_cnt = 0, offline = false) => {
    const by_scenario = summaryCompute(pair_res_li, s3_file_cnt),
      svg_txt = svgRender(by_scenario, pair_res_li.length),
      local_svg = resolve(conf.bench_dir, 'chart.svg'),
      cached_url = await cachedUrlLoad(conf)
    write(local_svg, svg_txt)
    if (offline) {
      return [cached_url, by_scenario]
    }
    let img_url = cached_url
    try {
      let remote_url
      try {
        const { default: svgUp } = await import('@i18n.site/s3up/svg.js')
        remote_url = await svgUp(svg_txt)
      } catch {
        remote_url = await uploadViaS3(svg_txt)
      }
      if (remote_url) {
        img_url = remote_url
      }
    } catch (err) {
      console.warn(
        's3up upload skipped, saved local chart.svg:',
        err?.message ?? err
      )
    }
    return [img_url, by_scenario]
  }

export { chartBuild, summaryCompute }
