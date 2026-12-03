#!/usr/bin/env -S bun
import confLoad from './confLoad.js'
import deployAll from './deploy.js'
import { benchAll, cliOptsParse, confSelect, renderOnly } from './bench.js'
import cleanAll from './clean.js'

if (import.meta.main) {
  const opts = cliOptsParse(),
    conf = confSelect(await confLoad(), opts)

  if (opts.do_render) {
    await renderOnly(conf, opts.offline)
  } else {
    try {
      // Mandatory pre-run sweep: kill residual remote processes and wipe stale dirs.
      await cleanAll(conf)
      const corpus = await deployAll(conf, opts.do_build, conf.host_li)
      await benchAll(conf, corpus, opts.offline)
    } finally {
      // Post-run (success, failure or timeout) reclaims processes and prints CLEAN_OK.
      await cleanAll(conf)
    }
  }
}
