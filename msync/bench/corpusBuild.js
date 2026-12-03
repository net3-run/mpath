import { existsSync } from 'fs'
import { resolve } from 'path'
import { fileSha256, hostMust, shQuote, treeSha256 } from './hostExec.js'

const corpusPy = (corpus_dir, src_msync, src_core) =>
    'import os,glob,shutil,tarfile,lzma,io\n' +
    'CORPUS=' +
    JSON.stringify(corpus_dir) +
    '\n' +
    'dst=os.path.join(CORPUS,"s3_many_small")\n' +
    'if os.path.exists(CORPUS):shutil.rmtree(CORPUS)\n' +
    'os.makedirs(dst,exist_ok=True)\n' +
    'sources=[("msync_src",' +
    JSON.stringify(src_msync) +
    '),("mpath_core",' +
    JSON.stringify(src_core) +
    ')]\n' +
    'regs=sorted(glob.glob(os.path.expanduser("~/.cargo/registry/src/*")))\n' +
    'reg=regs[0] if regs else ""\n' +
    'def copy_tree(name,src,max_b=None,cur=0):\n' +
    '  tr=os.path.join(dst,name);add=0\n' +
    '  for r,ds,fs in os.walk(src):\n' +
    '    ds[:]=sorted(d for d in ds if d not in("target",".git","node_modules"))\n' +
    '    rel=os.path.relpath(r,src);od=tr if rel=="." else os.path.join(tr,rel)\n' +
    '    os.makedirs(od,exist_ok=True)\n' +
    '    for fn in sorted(fs):\n' +
    '      sp=os.path.join(r,fn)\n' +
    '      if os.path.islink(sp) or not os.path.isfile(sp):continue\n' +
    '      sz=os.path.getsize(sp)\n' +
    '      if sz>524288:continue\n' +
    '      shutil.copy2(sp,os.path.join(od,fn));add+=sz\n' +
    '      if max_b is not None and cur+add>=max_b:return add\n' +
    '  return add\n' +
    'tot=0\n' +
    'for nm,sp in sources:\n' +
    '  if os.path.isdir(sp):tot+=copy_tree(nm,sp)\n' +
    'crates=sorted(d for d in os.listdir(reg) if os.path.isdir(os.path.join(reg,d))) if reg else []\n' +
    'for cr in crates:\n' +
    '  if tot>=17500000:break\n' +
    '  tot+=copy_tree("reg/"+cr,os.path.join(reg,cr),17500000,tot)\n' +
    's2=os.path.join(CORPUS,"s2_comp.tar")\n' +
    'with tarfile.open(s2,"w") as tf:tf.add(dst,arcname="src_tree")\n' +
    's1=os.path.join(CORPUS,"s1_incomp.tar.xz")\n' +
    'xz=lzma.LZMACompressor(preset=3);bio=io.BytesIO()\n' +
    'with open(s1,"wb") as fo:\n' +
    '  ts=tarfile.open(fileobj=bio,mode="w")\n' +
    '  for cr in(crates if crates else [src_msync]):\n' +
    '    cp=os.path.join(reg,cr) if crates else cr\n' +
    '    for r,ds,fs in os.walk(cp):\n' +
    '      ds[:]=sorted(d for d in ds if d not in("target",".git"))\n' +
    '      for fn in sorted(fs):\n' +
    '        sp=os.path.join(r,fn)\n' +
    '        if not os.path.islink(sp) and os.path.isfile(sp):ts.add(sp,arcname=os.path.relpath(sp,cp))\n' +
    '    bio.seek(0);ch=bio.read()\n' +
    '    if ch:fo.write(xz.compress(ch));bio.seek(0);bio.truncate(0)\n' +
    '    if fo.tell()>=15800000:break\n' +
    '  ts.close();rem=bio.getvalue()\n' +
    '  if rem:fo.write(xz.compress(rem))\n' +
    '  fo.write(xz.flush())\n' +
    'base=open(s2,"rb").read();patch=bytearray()\n' +
    'for r,_,fs in os.walk(dst):\n' +
    '  for fn in sorted(fs):\n' +
    '    if fn.endswith(".rs"):\n' +
    '      patch.extend(open(os.path.join(r,fn),"rb").read())\n' +
    '      if len(patch)>=65536:break\n' +
    '  if len(patch)>=65536:break\n' +
    'p64=bytes(patch[:65536])\n' +
    'with open(os.path.join(CORPUS,"s4_inc_tail.tar"),"wb") as f:\n' +
    '  f.write(base[:-65536]);f.write(p64);f.write(p64)\n' +
    'mid=len(base)//2\n' +
    'with open(os.path.join(CORPUS,"s5_inc_mid.tar"),"wb") as f:\n' +
    '  f.write(base[:mid]);f.write(p64);f.write(base[mid:])\n',
  corpusEnsure = async (conf) => {
    const { repo_root, host_map } = conf,
      local_host = host_map.local,
      work_root = local_host.work_root,
      corpus_dir = work_root + '/corpus',
      sentinel = corpus_dir + '/s5_inc_mid.tar',
      src_msync = resolve(repo_root, 'msync/src'),
      src_core = resolve(repo_root, 'mpath-core/src')
    if (!existsSync(sentinel)) {
      await hostMust(
        local_host,
        'python3 -c ' + shQuote(corpusPy(corpus_dir, src_msync, src_core)),
        180000
      )
    }
    const bundle_path = work_root + '/corpus.tar.gz'
    if (!existsSync(bundle_path)) {
      await hostMust(
        local_host,
        'tar -C ' +
          shQuote(work_root) +
          ' -czf ' +
          shQuote(bundle_path) +
          ' corpus',
        120000
      )
    }
    const [corpus_sha, s1_sha, s2_sha, s3_sha, s4_sha, s5_sha] =
      await Promise.all([
        treeSha256(local_host, corpus_dir),
        fileSha256(local_host, corpus_dir + '/s1_incomp.tar.xz'),
        fileSha256(local_host, corpus_dir + '/s2_comp.tar'),
        treeSha256(local_host, corpus_dir + '/s3_many_small'),
        fileSha256(local_host, corpus_dir + '/s4_inc_tail.tar'),
        fileSha256(local_host, corpus_dir + '/s5_inc_mid.tar')
      ])
    return {
      corpus_dir,
      bundle_path,
      corpus_sha,
      digest_map: {
        s1_xz: s1_sha,
        s2_tar: s2_sha,
        s3_small: s3_sha,
        s4_inc_tail: s4_sha,
        s5_inc_mid: s5_sha
      }
    }
  }

export default corpusEnsure
