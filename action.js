export const env = {
  RUSTC_WRAPPER: ''
}

export const test = {
  pkg_li: [
    'mpath-cc',
    'mpath-codec',
    'mpath-core',
    'mpath-ctl',
    'mpath-link',
    'mpath-nat',
    'mpath-obfs',
    'mpath-punch',
    'mpath-qio',
    'mpath-boot',
    'mpath-ssh',
    'mpath-sim',
    'msync',
    'bbb-term',
    'bbb'
  ]
}

export const bench = {
  package: 'mpath-core',
  bench_name: 'core_hotpath',
  profile: 'bench',
  sleep_sec: 1
}
