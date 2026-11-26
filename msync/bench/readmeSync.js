import { existsSync } from 'fs'
import { resolve } from 'path'
import read from '@1-/read'
import write from '@3-/write'
import { scenarioZhMap } from './scenario.js'

const SUMMARY_START = '<!-- BENCH_SUMMARY_START -->',
  SUMMARY_END = '<!-- BENCH_SUMMARY_END -->',
  DETAIL_START = '<!-- BENCH_DETAIL_START -->',
  DETAIL_END = '<!-- BENCH_DETAIL_END -->',
  ratioFmt = (r, censored) => (r > 0 ? (censored ? '≥' : '') + r.toFixed(2) + 'x' : '-'),
  rsyncCellFmt = (wall_s, timeout_s) => {
    if (wall_s > 0) {
      return wall_s.toFixed(3)
    }
    if (timeout_s) {
      return '>' + timeout_s + 's (超时)'
    }
    return '-'
  },
  rsyncSummaryFmt = (gm_s, timeout_cnt) => {
    if (gm_s <= 0) {
      return '-'
    }
    const val = gm_s.toFixed(2)
    return timeout_cnt > 0 ? '≥' + val + ' (' + timeout_cnt + '超时)' : val
  },
  lossPctFmt = (ppm) => ((Number(ppm) || 0) / 10000).toFixed(2) + '%',
  wireFmt = (byte_cnt) => {
    if (!Number.isFinite(byte_cnt) || byte_cnt <= 0) {
      return '-'
    }
    return byte_cnt >= 1048576
      ? (byte_cnt / 1048576).toFixed(2) + ' MiB'
      : (byte_cnt / 1024).toFixed(1) + ' KiB'
  },
  summaryBlockBuild = (svg_alt, img_url, by_scenario, pair_cnt, scenario_zh) => {
    const line_li = [
      SUMMARY_START,
      '跨 ' +
        pair_cnt +
        ' 组真实公网链路（4 端口 UDP 聚合，对比 `rsync`；超时链路按超时下界计入同口径几何平均 `≥`）：',
      '',
      '![' + svg_alt + '](' + img_url + ')',
      '',
      '| 测试场景 | msync (s) | rsync -a (s) | rsync -az (s) | 相对 -a 加速 | 相对 -az 加速 |',
      '| :--- | ---: | ---: | ---: | ---: | ---: |'
    ]
    for (const [key, title] of Object.entries(scenario_zh)) {
      const {
        gm_net3_s,
        gm_rsync_a_s,
        timeout_a_cnt,
        gm_rsync_az_s,
        timeout_az_cnt,
        speedup_vs_a,
        speedup_vs_az
      } = by_scenario[key]
      line_li.push(
        '| ' +
          title +
          ' | ' +
          gm_net3_s.toFixed(2) +
          ' | ' +
          rsyncSummaryFmt(gm_rsync_a_s, timeout_a_cnt) +
          ' | ' +
          rsyncSummaryFmt(gm_rsync_az_s, timeout_az_cnt) +
          ' | ' +
          ratioFmt(speedup_vs_a, timeout_a_cnt > 0) +
          ' | ' +
          ratioFmt(speedup_vs_az, timeout_az_cnt > 0) +
          ' |'
      )
    }
    line_li.push(SUMMARY_END)
    return line_li.join('\n')
  },
  detailBlockBuild = (result, scenario_zh) => {
    const { pair_res_li, smooth_li, pull_res, generated_at } = result,
      line_li = [
        DETAIL_START,
        '评测时间：' + generated_at + '；每组测试均在传输前后校验全量 SHA256 一致性。',
        ''
      ]
    for (const { pair, rsync_mode, scenarios } of pair_res_li) {
      line_li.push('### ' + pair + '（rsync 通道：' + rsync_mode + '）')
      line_li.push('')
      line_li.push(
        '| 场景 | msync (s) | 线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |'
      )
      line_li.push('| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |')
      for (const [key, title] of Object.entries(scenario_zh)) {
        const row = scenarios[key]
        if (!row) {
          continue
        }
        const {
          msync: { wall_s, wire_bytes, throughput_mbps, loss_retransmits, loss_ppm },
          rsync_a_s,
          rsync_a_timeout_s,
          rsync_az_s,
          rsync_az_timeout_s
        } = row
        line_li.push(
          '| ' +
            title +
            ' | ' +
            wall_s.toFixed(3) +
            ' | ' +
            wireFmt(wire_bytes) +
            ' | ' +
            Number(throughput_mbps ?? 0).toFixed(2) +
            ' | ' +
            (loss_retransmits ?? 0) +
            ' | ' +
            lossPctFmt(loss_ppm) +
            ' | ' +
            rsyncCellFmt(rsync_a_s, rsync_a_timeout_s) +
            ' | ' +
            rsyncCellFmt(rsync_az_s, rsync_az_timeout_s) +
            ' |'
        )
      }
      line_li.push('')
    }
    if (smooth_li?.length) {
      line_li.push('### 不卡模式与拉取验证')
      line_li.push('')
      for (const { pair, wall_s, wire_bytes } of smooth_li) {
        line_li.push(
          '- `--cc smooth` `' +
            pair +
            '`：`s1_incomp.tar.xz` 耗时 `' +
            wall_s.toFixed(3) +
            's`，线传输 `' +
            wireFmt(wire_bytes) +
            '`，SHA256 一致。'
        )
      }
      if (pull_res) {
        const { pair, wall_s, throughput_mbps } = pull_res
        line_li.push(
          '- `pull` `' +
            pair +
            '`：`s1_incomp.tar.xz` 耗时 `' +
            wall_s.toFixed(3) +
            's`，速率 `' +
            Number(throughput_mbps ?? 0).toFixed(2) +
            ' Mbps`，SHA256 一致。'
        )
      }
      line_li.push('')
    }
    line_li.push(DETAIL_END)
    return line_li.join('\n')
  },
  blockReplace = (src, start_tag, end_tag, block) => {
    const a = src.indexOf(start_tag),
      b = src.indexOf(end_tag)
    if (a >= 0 && b > a) {
      return src.slice(0, a) + block + src.slice(b + end_tag.length)
    }
    return src
  },
  readmeUpdate = async (conf, result, img_url, by_scenario) => {
    const json_path = resolve(conf.bench_dir, 'result.json')
    write(json_path, JSON.stringify(result, null, 2) + '\n')
    const { readme_path, svg_alt } = conf
    if (!existsSync(readme_path)) {
      return
    }
    let txt = await read(readme_path)
    const scenario_zh = scenarioZhMap(result.s3_file_cnt),
      sum_block = summaryBlockBuild(
        svg_alt,
        img_url,
        by_scenario,
        result.pair_res_li.length,
        scenario_zh
      ),
      det_block = detailBlockBuild(result, scenario_zh)
    txt = blockReplace(txt, SUMMARY_START, SUMMARY_END, sum_block)
    txt = blockReplace(txt, DETAIL_START, DETAIL_END, det_block)
    write(readme_path, txt)
  }

export default readmeUpdate
