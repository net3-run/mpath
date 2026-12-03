#!/usr/bin/env -S bun
import confLoad from './confLoad.js'
import { benchCleanAll } from './hostExec.js'

const allClean = async (conf) => benchCleanAll(conf.host_li)

if (import.meta.main) {
  const conf = await confLoad()
  await allClean(conf)
}

export default allClean
