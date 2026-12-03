#!/usr/bin/env -S bun
import { resolve } from 'path'
import write from '@3-/write'
import {
  svgImgLi,
  tableMd,
  textReadQuiet
} from '@i18n.site/rs.action/util/benchMd.js'
import confLoad from './confLoad.js'
import { chartBuild } from './chartSvg.js'
import { scenarioZhMap } from './scenario.js'

const ratioFmt = (r, censored) =>
    r > 0 ? (censored ? '≥' : '') + r.toFixed(2) + 'x' : '-',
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
  jsonReadQuiet = async (file_path) => {
    const raw = await textReadQuiet(file_path)
    return raw ? JSON.parse(raw) : null
  },
  criterionOverviewBuild = (criterion) => {
    if (!criterion) {
      return []
    }
    const line_li = ['', '### 核心组件微基准与跨平台测试', '']
    if (
      Array.isArray(criterion.core_host_li) &&
      criterion.core_host_li.length
    ) {
      const row_li = criterion.core_host_li.map((row) => [
        '`' + row.host + '`',
        row.arch || '-',
        row.hdr_encode_decode || '-',
        row.reassemble_1mib || '-',
        row.session_4path_5pct || '-'
      ])
      line_li.push(
        tableMd(
          [
            '主机',
            '系统架构',
            '包头编解码',
            '1 MiB 乱序重组',
            '4路 5%丢包恢复'
          ],
          row_li,
          2,
          ':---'
        ),
        ''
      )
    }
    if (
      Array.isArray(criterion.msync_hotpath_li) &&
      criterion.msync_hotpath_li.length
    ) {
      const row_li = criterion.msync_hotpath_li.map((row) => [
        '`' + row.name + '`',
        row.median,
        row.throughput || '-'
      ])
      line_li.push(
        '本机 `msync` 微基准（`cargo bench -p msync --bench sync_hotpath`）：',
        '',
        tableMd(['基准项', '中位耗时', '吞吐量'], row_li, 1, ':---'),
        ''
      )
    }
    return line_li
  },
  overviewMdBuild = (
    svg_alt,
    img_url,
    by_scenario,
    pair_cnt,
    scenario_zh,
    criterion
  ) => {
    const row_li = Object.entries(scenario_zh).map(([key, title]) => {
        const {
          gm_net3_s,
          gm_rsync_a_s,
          timeout_a_cnt,
          gm_rsync_az_s,
          timeout_az_cnt,
          speedup_vs_a,
          speedup_vs_az
        } = by_scenario[key]
        return [
          title,
          gm_net3_s.toFixed(2),
          rsyncSummaryFmt(gm_rsync_a_s, timeout_a_cnt),
          rsyncSummaryFmt(gm_rsync_az_s, timeout_az_cnt),
          ratioFmt(speedup_vs_a, timeout_a_cnt > 0),
          ratioFmt(speedup_vs_az, timeout_az_cnt > 0)
        ]
      }),
      line_li = [
        '跨 ' +
          pair_cnt +
          ' 组真实公网链路（4 端口 UDP 聚合，对比 `rsync`；超时链路按超时下界计入同口径几何平均 `≥`）：',
        '',
        ...svgImgLi(svg_alt, img_url),
        tableMd(
          [
            '测试场景',
            'msync (s)',
            'rsync -a (s)',
            'rsync -az (s)',
            '相对 -a 加速',
            '相对 -az 加速'
          ],
          row_li,
          1,
          ':---'
        ),
        ...criterionOverviewBuild(criterion)
      ]
    return line_li.join('\n').trimEnd() + '\n'
  },
  rsTestDetailBuild = (rs_test) => {
    if (
      !rs_test ||
      !Array.isArray(rs_test.host_li) ||
      !rs_test.host_li.length
    ) {
      return []
    }
    const row_li = rs_test.host_li.map((row) => [
      '`' + row.host + '`',
      row.platform || '-',
      row.builder || '-',
      row.hio || '-',
      row.mpath || '-'
    ])
    return [
      '### 11 台异构主机测试矩阵（`rs.test`）',
      '',
      tableMd(
        [
          '主机',
          '平台/架构',
          '构建节点',
          'hio_dns + hio_udp',
          'mpath 15 crates'
        ],
        row_li,
        [],
        ':---'
      ),
      ''
    ]
  },
  detailMdBuild = (result, scenario_zh, rs_test) => {
    const { pair_res_li, smooth_li, pull_res, generated_at } = result,
      line_li = [
        '评测时间：' +
          generated_at +
          '；每组测试均在传输前后校验全量 SHA256 一致性。',
        ''
      ]
    for (const { pair, rsync_mode, scenarios } of pair_res_li) {
      const row_li = []
      for (const [key, title] of Object.entries(scenario_zh)) {
        const row = scenarios[key]
        if (!row) {
          continue
        }
        const {
          msync: {
            wall_s,
            wire_bytes,
            throughput_mbps,
            loss_retransmits,
            loss_ppm
          },
          rsync_a_s,
          rsync_a_timeout_s,
          rsync_az_s,
          rsync_az_timeout_s
        } = row
        row_li.push([
          title,
          wall_s.toFixed(3),
          wireFmt(wire_bytes),
          Number(throughput_mbps ?? 0).toFixed(2),
          String(loss_retransmits ?? 0),
          lossPctFmt(loss_ppm),
          rsyncCellFmt(rsync_a_s, rsync_a_timeout_s),
          rsyncCellFmt(rsync_az_s, rsync_az_timeout_s)
        ])
      }
      line_li.push(
        '### ' + pair + '（rsync 通道：' + rsync_mode + '）',
        '',
        tableMd(
          [
            '场景',
            'msync (s)',
            '线传输量',
            '速率 (Mbps)',
            '重传数',
            '丢包率',
            'rsync -a (s)',
            'rsync -az (s)'
          ],
          row_li,
          1,
          ':---'
        ),
        ''
      )
    }
    if (smooth_li?.length || pull_res) {
      line_li.push('### 不卡模式与拉取验证', '')
      for (const { pair, wall_s, wire_bytes } of smooth_li ?? []) {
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
    line_li.push(...rsTestDetailBuild(rs_test))
    return line_li.join('\n').trimEnd() + '\n'
  },
  mdGen = async (conf, result, img_url, by_scenario) => {
    const { bench_dir, overview_path, detail_path, svg_alt } = conf,
      json_path = resolve(bench_dir, 'result.json'),
      rs_test =
        result.rs_test ??
        (await jsonReadQuiet(resolve(bench_dir, 'rs_test.json'))),
      criterion =
        result.criterion ??
        (await jsonReadQuiet(resolve(bench_dir, 'criterion.json'))),
      scenario_zh = scenarioZhMap(result.s3_file_cnt),
      overview_md = overviewMdBuild(
        svg_alt,
        img_url,
        by_scenario,
        result.pair_res_li.length,
        scenario_zh,
        criterion
      ),
      detail_md = detailMdBuild(result, scenario_zh, rs_test)
    write(json_path, JSON.stringify(result, null, 2) + '\n')
    write(overview_path, overview_md)
    write(detail_path, detail_md)
  }

if (import.meta.main) {
  const conf = await confLoad(),
    offline = Bun.argv.includes('--offline'),
    result = await jsonReadQuiet(resolve(conf.bench_dir, 'result.json'))
  if (!result) {
    throw new Error('missing result.json in ' + conf.bench_dir)
  }
  const [img_url, by_scenario] = await chartBuild(
    conf,
    result.pair_res_li,
    result.s3_file_cnt,
    offline
  )
  await mdGen(conf, result, img_url, by_scenario)
}

export default mdGen
