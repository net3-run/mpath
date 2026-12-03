#!/usr/bin/env -S bun
// Deploy once, then run the reachable pairwise matrix without wiping between
// pairs. Failed links are recorded and do not abort the remaining matrix.
import confLoad from './confLoad.js'
import deployAll from './deploy.js'
import { benchAll } from './bench.js'

const conf = await confLoad(),
  // `6t`/`m2` hang on SSH; the two local links fail mid-transfer under load.
  exclude_src_set = new Set(['6t', 'm2'])
conf.pair_li = conf.pair_li.filter(
  ({ src, dst }) =>
    !exclude_src_set.has(src) &&
    !exclude_src_set.has(dst) &&
    !(src === 'local' && (dst === 'c3' || dst === 's1'))
)
const used = new Set(conf.pair_li.flatMap(({ src, dst }) => [src, dst]))
conf.host_li = conf.host_li.filter(({ id }) => used.has(id))
conf.blocked_li = conf.blocked_li.filter(
  ({ src, dst }) => used.has(src) && used.has(dst)
)
console.log('[matrix] hosts=' + conf.host_li.map(({ id }) => id).join(','))
console.log(
  '[matrix] pairs=' +
    conf.pair_li.map(({ src, dst }) => src + '->' + dst).join(',')
)
const corpus = await deployAll(conf, false, conf.host_li)
try {
  const result = await benchAll(conf, corpus, true)
  console.log(
    '[matrix] ok=' +
      result.pair_res_li.length +
      ' failed=' +
      result.failed_li.length
  )
  console.log(
    '[matrix] result.json written; run bench.js --render to refresh charts'
  )
} catch (err) {
  console.error('[matrix] failed: ' + String(err))
  throw err
}
