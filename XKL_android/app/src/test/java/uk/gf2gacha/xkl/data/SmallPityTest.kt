package uk.gf2gacha.xkl.data

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * 小保底口径回归用例：歪后下一金必为 UP，那颗大保底金不是一次 50/50，不能进分母。
 */
class SmallPityTest {

    private fun hit(wai: Boolean) = SsrHit(
        time = 0L,
        itemId = if (wai) 11047 else 1088,
        name = if (wai) "梅扎露娜" else "破坏者",
        costDraws = 1,
        isWai = wai
    )

    private fun stats(vararg wai: Boolean) = SmallPity.of(wai.map { hit(it) })

    @Test
    fun `没有五星时小保底次数为 0`() {
        val stats = SmallPity.of(emptyList<SsrHit>())
        assertEquals(0, stats.attempts)
        assertEquals(0, stats.wai)
        assertEquals(0.0, stats.notWaiRate, 1e-9)
    }

    @Test
    fun `歪后的大保底 UP 不进分母`() {
        val stats = stats(true, false)
        assertEquals(1, stats.attempts)
        assertEquals(1, stats.wai)
        assertEquals(0.0, stats.notWaiRate, 1e-9)
    }

    @Test
    fun `两次小保底都中`() {
        val stats = stats(false, false)
        assertEquals(2, stats.attempts)
        assertEquals(0, stats.wai)
        assertEquals(1.0, stats.notWaiRate, 1e-9)
    }

    @Test
    fun `小保底中一金后歪再吃大保底`() {
        val stats = stats(false, true, false)
        assertEquals(2, stats.attempts)
        assertEquals(1, stats.wai)
        assertEquals(0.5, stats.notWaiRate, 1e-9)
    }

    @Test
    fun `两次小保底都歪`() {
        val stats = stats(true, false, true)
        assertEquals(2, stats.attempts)
        assertEquals(2, stats.wai)
        assertEquals(0.0, stats.notWaiRate, 1e-9)
    }

    @Test
    fun `末尾的歪也算一次小保底`() {
        val stats = stats(false, true)
        assertEquals(2, stats.attempts)
        assertEquals(1, stats.wai)
        assertEquals(0.5, stats.notWaiRate, 1e-9)
    }

    @Test
    fun `连续歪按数据异常处理，各计一次失败且不丢状态`() {
        val stats = stats(true, true)
        assertEquals(2, stats.attempts)
        assertEquals(2, stats.wai)
        assertEquals(0.0, stats.notWaiRate, 1e-9)
    }

    @Test
    fun `多池合计时每个池子的大保底状态相互独立`() {
        val character = PoolResult(3, "角色池", false, emptyList(), listOf(hit(true), hit(false)), 0)
        val weapon = PoolResult(4, "武器池", true, emptyList(), listOf(hit(true), hit(false)), 0)
        val stats = SmallPity.of(listOf(character, weapon))
        assertEquals(2, stats.attempts)
        assertEquals(2, stats.wai)
        assertEquals(0.0, stats.notWaiRate, 1e-9)
    }
}
