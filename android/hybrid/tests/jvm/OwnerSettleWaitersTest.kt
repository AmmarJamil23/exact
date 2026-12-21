package exact.android

internal fun testOwnerSettleWaiters() {
    fun waiter(target: Long, label: String) = OwnerSettleWaiter(target, followUpAllowed = true) {
        error("The owner ran $label before posting it to the UI")
    }

    val first = waiter(7, "first")
    val second = waiter(7, "second")
    val later = waiter(8, "later")
    val waiters = arrayListOf(first, second, later)
    check(waiters.takeReadyOnDelta(0, 7).isNullOrEmpty())
    check(waiters.takeReadyOnDelta(7, 8).isNullOrEmpty())
    check(waiters.takeReadyOnNoDelta(7, pending = true, inFlight = true).isNullOrEmpty())
    check(waiters.takeReadyOnDelta(8, 9) == listOf(first.action, second.action))

    val current = waiter(9, "current")
    val withheld = waiter(10, "withheld")
    waiters.add(current)
    waiters.add(withheld)
    // Acknowledging the previous flight does not imply that the follow-up
    // could be measured. Even the already-acknowledged waiter must wait.
    repeat(2) { check(waiters.takeReadyOnNoDelta(9, pending = true, inFlight = false).isNullOrEmpty()) }
    check(waiters.takeReadyOnNoDelta(9, pending = true, inFlight = true) == listOf(later.action, current.action))
    check(waiters.takeReadyOnNoDelta(0, pending = false, inFlight = false) == listOf(withheld.action))
    check(waiters.isEmpty())
}
