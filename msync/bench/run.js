#!/usr/bin/env -S bun
import confLoad from './confLoad.js'
import deployAll from './deploy.js'
import benchAll from './bench.js'
import cleanAll from './clean.js'

const do_build = Bun.argv.includes('--build'),
  conf = await confLoad()

try {
  // Mandatory pre-run sweep: kill residual remote processes and wipe stale dirs.
  await cleanAll(conf)
  const corpus = await deployAll(conf, do_build)
  await benchAll(conf, corpus)
} finally {
  // Post-run (success, failure or timeout) reclaims processes and prints CLEAN_OK.
  await cleanAll(conf)
}
