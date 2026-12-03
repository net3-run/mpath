import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { svgImgLi, tableMd } from '@i18n.site/rs.action/util/benchMd.js'
import { SVG_ALT } from './svgGen.js'

const fmtNum = (val, digits = 2) => Number(val ?? 0).toFixed(digits),
  overviewRender = (host_data_li, img_url, summary) => {
    const { obfs_geom_li, term_geom, mux_geom } = summary,
      host_cnt = host_data_li.length,
      obfs_rows = obfs_geom_li.map((r) => [
        String(r.size),
        fmtNum(r.obfs_mib_s, 1),
        fmtNum(r.aead_mib_s, 1),
        fmtNum(r.obfs_ns, 1),
        fmtNum(r.aead_ns, 1),
        fmtNum(r.speedup, 2) + 'x'
      ]),
      line_li = [
        '基于 ' +
          host_cnt +
          ' 台异构实机（同机同频、确定性 `parity` 校验通过）的几何平均对比结果：',
        '',
        ...svgImgLi(SVG_ALT, img_url),
        '吞吐单位为 `MiB/s`，往返编解码延迟单位为 `ns/op`：',
        '',
        tableMd(
          [
            '负载字节',
            'mpath-obfs (MiB/s)',
            'AES-128-GCM (MiB/s)',
            'mpath-obfs (ns)',
            'AES-128-GCM (ns)',
            '加速比'
          ],
          obfs_rows,
          1
        ),
        '',
        '终端状态机与共享端口多路复用汇总（几何平均）：',
        '',
        tableMd(
          ['指标', '实测均值'],
          [
            [
              '`bbb-term` VT 解析 (200x60)',
              fmtNum(term_geom.vt_parse_mib_s, 1) + ' MiB/s'
            ],
            [
              '`bbb-term` 屏幕差异 / ANSI 渲染',
              fmtNum(term_geom.diff_us, 1) +
                ' us / ' +
                fmtNum(term_geom.render_ansi_us, 1) +
                ' us'
            ],
            [
              '`bbb-term` 按键预测响应',
              fmtNum(term_geom.predict_ns, 1) + ' ns/op'
            ],
            [
              '`HioMpMux` 4 会话共享端口转发',
              fmtNum(mux_geom.mux_kpps, 1) +
                ' Kpps (' +
                fmtNum(mux_geom.mux_us_per_pkt, 2) +
                ' us/pkt)'
            ],
            [
              '回环按键 RTT (P50 / P95)',
              fmtNum(mux_geom.rtt_p50_us, 1) +
                ' / ' +
                fmtNum(mux_geom.rtt_p95_us, 1) +
                ' us'
            ],
            [
              'UDP 换端口漫游切换延迟',
              fmtNum(mux_geom.roam_switch_us, 1) + ' us'
            ]
          ],
          1
        )
      ]
    return line_li.join('\n').trimEnd() + '\n'
  },
  detailRender = (host_data_li, generated_at) => {
    const host_rows = host_data_li.map(([name, d]) => [
        '`' + name + '`',
        d.host.os + '/' + d.host.arch,
        d.host.cpu,
        '`' + d.parity.obfs_hex + '`',
        '`' + d.parity.term_hex + '`'
      ]),
      obfs_detail_rows = [],
      term_detail_rows = [],
      mux_detail_rows = []

    for (const [name, d] of host_data_li) {
      for (const r of d.obfs) {
        const speedup = r.aead_mib_s > 0 ? r.obfs_mib_s / r.aead_mib_s : 0
        obfs_detail_rows.push([
          '`' + name + '`',
          String(r.size),
          fmtNum(r.obfs_mib_s, 1),
          fmtNum(r.aead_mib_s, 1),
          fmtNum(r.obfs_ns, 1),
          fmtNum(r.aead_ns, 1),
          fmtNum(speedup, 2) + 'x'
        ])
      }
      term_detail_rows.push([
        '`' + name + '`',
        fmtNum(d.term.vt_parse_mib_s, 1),
        fmtNum(d.term.vt_parse_us, 1),
        fmtNum(d.term.diff_us, 2),
        fmtNum(d.term.render_ansi_us, 2),
        fmtNum(d.term.predict_ns, 1)
      ])
      mux_detail_rows.push([
        '`' + name + '`',
        fmtNum(d.mux.mux_kpps, 1),
        fmtNum(d.mux.mux_us_per_pkt, 2),
        fmtNum(d.mux.rtt_p50_us, 1),
        fmtNum(d.mux.rtt_p95_us, 1),
        fmtNum(d.mux.roam_switch_us, 1)
      ])
    }

    const line_li = [
      '评测时间：' +
        generated_at +
        '；全部主机均通过确定性结果指纹 `parity` 校验。',
      '',
      '### 实机环境与校验指纹',
      '',
      tableMd(
        ['主机', '系统架构', '处理器', 'Obfs Parity', 'Term Parity'],
        host_rows,
        []
      ),
      '',
      '### 混淆收发与 AES-128-GCM 对比明细',
      '',
      '单位：吞吐 `MiB/s`，单次封包+解包延迟 `ns`。',
      '',
      tableMd(
        [
          '主机',
          '字节数',
          'Obfs (MiB/s)',
          'AES-GCM (MiB/s)',
          'Obfs (ns)',
          'AES-GCM (ns)',
          '加速比'
        ],
        obfs_detail_rows,
        1
      ),
      '',
      '### 终端状态机渲染明细',
      '',
      '单位：VT 解析吞吐 `MiB/s`、解析/差异/渲染延迟 `us`、本地按键预测 `ns`。',
      '',
      tableMd(
        [
          '主机',
          'VT 解析 (MiB/s)',
          'VT 解析 (us)',
          'Diff (us)',
          'ANSI 渲染 (us)',
          '预测 (ns)'
        ],
        term_detail_rows,
        1
      ),
      '',
      '### 共享端口复用与回环漫游明细',
      '',
      '单位：复用转发速率 `Kpps`、单包耗时 `us/pkt`、按键 RTT 与换端口漫游耗时 `us`。',
      '',
      tableMd(
        [
          '主机',
          '4会话转发 (Kpps)',
          '单包耗时 (us)',
          'RTT P50 (us)',
          'RTT P95 (us)',
          '漫游切换 (us)'
        ],
        mux_detail_rows,
        1
      )
    ]
    return line_li.join('\n').trimEnd() + '\n'
  }

export const mdGen = async (bench_md_dir, host_data_li, img_url, summary) => {
  await mkdir(bench_md_dir, { recursive: true })
  const now_iso = new Date().toISOString()
  await Promise.all([
    Bun.write(
      join(bench_md_dir, 'overview.md'),
      overviewRender(host_data_li, img_url, summary)
    ),
    Bun.write(
      join(bench_md_dir, 'detail.md'),
      detailRender(host_data_li, now_iso)
    )
  ])
}
