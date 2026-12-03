const KIND_FILE = 0,
  KIND_DIR = 1,
  KIND_INC = 2,
  SCENARIO_LI = [
    {
      key: 's1_xz',
      fname: 's1_incomp.tar.xz',
      kind: KIND_FILE,
      has_az: false,
      label_en: () => 'Incomp .tar.xz',
      label_zh: () => '不可压缩单文件 `.tar.xz`'
    },
    {
      key: 's2_tar',
      fname: 's2_comp.tar',
      kind: KIND_FILE,
      has_az: true,
      label_en: () => 'Comp .tar',
      label_zh: () => '可压缩单文件 `.tar`'
    },
    {
      key: 's3_small',
      fname: 's3_many_small',
      kind: KIND_DIR,
      has_az: true,
      label_en: (cnt) => (cnt > 0 ? cnt + ' ' : '') + 'Small Files',
      label_zh: (cnt) => (cnt > 0 ? cnt + ' 个' : '') + '解压小文件'
    },
    {
      key: 's4_inc_tail',
      fname: 's4_inc_tail.tar',
      kind: KIND_INC,
      has_az: true,
      label_en: () => 'Delta Tail (+64K)',
      label_zh: () => '尾部增量 +64 KiB'
    },
    {
      key: 's5_inc_mid',
      fname: 's5_inc_mid.tar',
      kind: KIND_INC,
      has_az: true,
      label_en: () => 'Delta Mid (+64K)',
      label_zh: () => '中间增量 +64 KiB'
    }
  ],
  scenarioLabelMap = (s3_file_cnt = 0) =>
    Object.fromEntries(
      SCENARIO_LI.map(({ key, label_en }) => [key, label_en(s3_file_cnt)])
    ),
  scenarioZhMap = (s3_file_cnt = 0) =>
    Object.fromEntries(
      SCENARIO_LI.map(({ key, label_zh }) => [key, label_zh(s3_file_cnt)])
    )

export {
  KIND_DIR,
  KIND_FILE,
  KIND_INC,
  SCENARIO_LI,
  scenarioLabelMap,
  scenarioZhMap
}
