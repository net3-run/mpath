#!/usr/bin/env -S bun
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { errThrow } from '@i18n.site/rs.action/const.js'
import { benchRun } from '@i18n.site/rs.action/run/bench.js'
import { parityAssert } from '@i18n.site/rs.action/util/benchMd.js'
import { routeSelectResolve } from './hostConf.js'
import { chartBuild } from './svgGen.js'
import { mdGen } from './mdGen.js'

const ERR_EMPTY = 10,
  ERR_PARITY = 11,
  ERR_TIMEOUT = 12,
  DEFAULT_TIMEOUT_SEC = 1800,
  BBB_DIR = resolve(import.meta.dirname, '..'),
  WS_ROOT = resolve(BBB_DIR, '..'),
  DATA_DIR = join(import.meta.dirname, 'data'),
  BENCH_MD_DIR = join(BBB_DIR, 'i18n', 'zh', 'bench'),
  argVal = (argv, flag) => {
    const idx = argv.indexOf(flag)
    return idx >= 0 && idx + 1 < argv.length ? argv[idx + 1] : ''
  },
  cliOptsParse = (argv = Bun.argv.slice(2)) => {
    const host_arg = argVal(argv, '--host'),
      timeout_raw = Number(argVal(argv, '--timeout')),
      timeout_sec =
        Number.isFinite(timeout_raw) && timeout_raw > 0
          ? timeout_raw
          : DEFAULT_TIMEOUT_SEC,
      local = argv.includes('--local'),
      host_li = local
        ? ['local']
        : host_arg && !argv.includes('--all')
          ? host_arg
              .split(',')
              .map((s) => s.trim())
              .filter(Boolean)
          : []
    return {
      local,
      host_arg,
      host_li,
      do_render: argv.includes('--render'),
      offline: argv.includes('--offline'),
      timeout_ms: timeout_sec * 1000
    }
  },
  dataReadAll = async () => {
    await mkdir(DATA_DIR, { recursive: true })
    const entry_li = (await readdir(DATA_DIR))
        .filter((f) => f.endsWith('.json'))
        .sort(),
      pair_li = []
    for (const file of entry_li) {
      const name = file.slice(0, -5),
        raw = await readFile(join(DATA_DIR, file), 'utf8'),
        data = JSON.parse(raw)
      if (data?.parity?.obfs_hex && data?.parity?.term_hex) {
        pair_li.push([name, data])
      }
    }
    return pair_li
  },
  benchCollect = async (opts) => {
    const probe_all = !opts.local && !opts.host_arg,
      selected_li = await routeSelectResolve(
        BBB_DIR,
        WS_ROOT,
        opts.host_li,
        probe_all
      )
    if (!selected_li.length) {
      errThrow(ERR_EMPTY, '没有可执行评测的可达主机')
    }
    await mkdir(DATA_DIR, { recursive: true })
    const timer = setTimeout(() => {
      errThrow(ERR_TIMEOUT, '多主机评测超时 (' + opts.timeout_ms / 1000 + 's)')
    }, opts.timeout_ms)

    try {
      const { result_li } = await benchRun({
        cwd: BBB_DIR,
        pkg_name: 'bbb',
        bench_name: 'bbb_bench',
        profile: 'bench',
        out_dir: DATA_DIR,
        out_file_fn: (host) => host.name + '.json',
        capture_stdout: true,
        cmd_arg_li: ['--json'],
        host_li: selected_li
      })
      if (!result_li.length) {
        errThrow(ERR_EMPTY, '未采集到任何评测结果')
      }
      for (const [host, out_path, elapsed_ms] of result_li) {
        const raw = await readFile(out_path, 'utf8'),
          parsed = JSON.parse(raw)
        await writeFile(out_path, JSON.stringify(parsed, null, 2) + '\n')
        console.log('[bench] ' + host.name + ' ok (' + elapsed_ms + ' ms)')
      }
    } finally {
      clearTimeout(timer)
    }
  },
  main = async () => {
    const opts = cliOptsParse()
    if (!opts.do_render) {
      await benchCollect(opts)
    }
    const host_data_li = await dataReadAll()
    if (!host_data_li.length) {
      errThrow(ERR_EMPTY, 'bench/data 中没有可用的 JSON 评测数据')
    }
    parityAssert(
      host_data_li,
      (p) => p.obfs_hex + ':' + p.term_hex,
      ([name]) => name,
      ERR_PARITY
    )
    const overview_path = join(BENCH_MD_DIR, 'overview.md'),
      [img_url, summary] = await chartBuild(
        overview_path,
        host_data_li,
        opts.offline
      )
    await mdGen(BENCH_MD_DIR, host_data_li, img_url, summary)
    console.log(
      '[render] hosts=' +
        host_data_li.length +
        ' svg=' +
        (img_url || 'offline-none')
    )
  }

await main()
