export const env = {
  RUSTC_WRAPPER: ''
}

export const bench = {
  package: 'bbb',
  bench_name: 'bbb_bench',
  profile: 'bench',
  sleep_sec: 1,
  capture_stdout: true,
  cmd_arg_li: ['--json']
}
