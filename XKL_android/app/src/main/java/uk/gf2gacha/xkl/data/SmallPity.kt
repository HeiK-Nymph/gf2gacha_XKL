package uk.gf2gacha.xkl.data

/**
 * 小保底口径的歪率统计（与 PC 版同一套规则）。
 *
 * 歪后下一金必为 UP（大保底），那颗大保底金不是一次 50/50，不能进分母；
 * 所以只在「未处于大保底」时抽出的五星才算一次小保底：
 *   - 歪       → 小保底次数 +1，并进入大保底
 *   - 大保底 UP → 不计入，退出大保底
 *   - 其余 UP   → 小保底次数 +1
 *
 * 输入必须按真实抽取顺序（旧→新），也就是 [Gf2Api.analyzeHits] 的输出顺序；
 * 这里不回看时间，调用方负责顺序。
 */
object SmallPity {

    data class Stats(val attempts: Int, val wai: Int) {
        /** 小保底不歪率；没有小保底记录时返回 0（展示层自己决定显示 "—"） */
        val notWaiRate: Double
            get() = if (attempts == 0) 0.0 else (attempts - wai).toDouble() / attempts
    }

    /** 单池：hits 必须是 analyzeHits 返回的旧→新顺序 */
    fun of(hits: List<SsrHit>): Stats {
        var attempts = 0
        var wai = 0
        var guaranteed = false
        for (hit in hits) {
            if (hit.isWai) {
                attempts += 1
                wai += 1
                guaranteed = true
            } else if (guaranteed) {
                guaranteed = false
            } else {
                attempts += 1
            }
        }
        return Stats(attempts, wai)
    }

    /** 多池合计（限定池 3/4/6/7），每个池子的大保底状态相互独立 */
    fun of(pools: Collection<PoolResult>): Stats {
        var attempts = 0
        var wai = 0
        for (pool in pools) {
            val stats = of(pool.ssrHits)
            attempts += stats.attempts
            wai += stats.wai
        }
        return Stats(attempts, wai)
    }
}
