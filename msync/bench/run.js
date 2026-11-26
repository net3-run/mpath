#!/usr/bin/env -S bun
import confLoad from './confLoad.js'
import deployAll from './deploy.js'
import benchAll from './bench.js'
import cleanAll from './clean.js'

const do_build = Bun.argv.includes('--build'),
  conf = await confLoad()

try {
  const corpus = await deployAll(conf, do_build)
  await benchAll(conf, corpus)
} finally {
  await cleanAll(conf)
}
