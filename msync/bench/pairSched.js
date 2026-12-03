const EXACT_EDGE_MAX = 24,
  CARD_WEIGHT = 1048576,
  edgeKey = ({ src, dst }) => src + '->' + dst,
  degMapBuild = (item_li) => {
    const deg_map = new Map()
    for (const { edge } of item_li) {
      const { src, dst } = edge
      deg_map.set(src, (deg_map.get(src) ?? 0) + 1)
      deg_map.set(dst, (deg_map.get(dst) ?? 0) + 1)
    }
    return deg_map
  },
  edgeScore = (deg_map, src, dst) =>
    CARD_WEIGHT + (deg_map.get(src) ?? 0) + (deg_map.get(dst) ?? 0),
  matchExact = (cand_li, deg_map) => {
    const scored_li = cand_li
        .map((item) => ({
          item,
          weight: edgeScore(deg_map, item.edge.src, item.edge.dst)
        }))
        .sort((a, b) => b.weight - a.weight),
      used_set = new Set(),
      suffix_li = Array.from({ length: scored_li.length + 1 }, () => 0)
    for (let i = scored_li.length - 1; i >= 0; --i) {
      suffix_li[i] = suffix_li[i + 1] + scored_li[i].weight
    }
    let best_score = 0,
      best_li = []
    const cur_li = [],
      dfs = (idx, acc) => {
        if (acc + suffix_li[idx] <= best_score) {
          return
        }
        if (acc > best_score) {
          best_score = acc
          best_li = cur_li.slice()
        }
        if (idx >= scored_li.length) {
          return
        }
        const { item, weight } = scored_li[idx],
          { src, dst } = item.edge
        if (!used_set.has(src) && !used_set.has(dst)) {
          used_set.add(src)
          used_set.add(dst)
          cur_li.push(item)
          dfs(idx + 1, acc + weight)
          cur_li.pop()
          used_set.delete(src)
          used_set.delete(dst)
        }
        dfs(idx + 1, acc)
      }
    dfs(0, 0)
    return best_li
  },
  matchGreedy = (cand_li, deg_map) => {
    const sorted_li = cand_li
        .slice()
        .sort(
          (a, b) =>
            (deg_map.get(b.edge.src) ?? 0) +
            (deg_map.get(b.edge.dst) ?? 0) -
            ((deg_map.get(a.edge.src) ?? 0) + (deg_map.get(a.edge.dst) ?? 0))
        ),
      used_set = new Set(),
      picked_li = []
    for (const item of sorted_li) {
      const { src, dst } = item.edge
      if (!used_set.has(src) && !used_set.has(dst)) {
        used_set.add(src)
        used_set.add(dst)
        picked_li.push(item)
      }
    }
    return picked_li
  },
  orthogonalPick = (pending_li, busy_set) => {
    const cand_li = pending_li.filter(
      ({ edge: { src, dst } }) => !busy_set.has(src) && !busy_set.has(dst)
    )
    if (cand_li.length === 0) {
      return []
    }
    const deg_map = degMapBuild(pending_li)
    return cand_li.length <= EXACT_EDGE_MAX
      ? matchExact(cand_li, deg_map)
      : matchGreedy(cand_li, deg_map)
  },
  schedRun = async (pair_li, runEdge, onStart, onDone) => {
    const pending_li = pair_li.map((edge, idx) => ({ edge, idx })),
      busy_set = new Set(),
      active_map = new Map(),
      out_li = Array.from({ length: pair_li.length })
    const tryFill = () => {
      const pick_li = orthogonalPick(pending_li, busy_set)
      if (pick_li.length === 0) {
        return
      }
      const pick_set = new Set(pick_li.map(({ idx }) => idx))
      for (let i = pending_li.length - 1; i >= 0; --i) {
        if (pick_set.has(pending_li[i].idx)) {
          pending_li.splice(i, 1)
        }
      }
      for (const { edge, idx } of pick_li) {
        const { src, dst } = edge,
          key = edgeKey(edge)
        busy_set.add(src)
        busy_set.add(dst)
        onStart?.(edge, busy_set.size / 2)
        const task_p = (async () => ({
          idx,
          key,
          edge,
          val: await runEdge(edge)
        }))()
        active_map.set(key, task_p)
      }
    }
    tryFill()
    try {
      while (active_map.size > 0) {
        const { idx, key, edge, val } = await Promise.race(active_map.values()),
          { src, dst } = edge
        active_map.delete(key)
        busy_set.delete(src)
        busy_set.delete(dst)
        out_li[idx] = val
        onDone?.(edge, val)
        tryFill()
      }
    } catch (err) {
      await Promise.allSettled(active_map.values())
      throw err
    }
    return out_li
  }

export { orthogonalPick, schedRun }
