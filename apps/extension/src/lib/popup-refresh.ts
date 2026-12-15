// Each popup owns a reader. Keep useful intermediate results while a newer
// poll is pending, but never let a late reply replace an already applied one.
export function createPopupRefresh<Status, Stats, Onboarding>(io: {
  readStatus: () => Promise<Status>
  applyStatus: (value: Status) => void
  readStats: () => Promise<Stats>
  applyStats: (value: Stats) => void
  readOnboarding: () => Promise<Onboarding>
  applyOnboarding: (value: Onboarding) => void
  resetLocal: () => void
}): () => Promise<void> {
  let issued = 0
  let applied = 0

  return async () => {
    const id = ++issued
    const result = await io.readStatus()
    if (id < applied) return
    applied = id
    io.applyStatus(result)

    try {
      const stats = await io.readStats()
      if (id !== applied) return
      io.applyStats(stats)
      const onboarding = await io.readOnboarding()
      if (id !== applied) return
      io.applyOnboarding(onboarding)
    } catch {
      if (id === applied) io.resetLocal()
    }
  }
}
