// Keep all samples available to the monitor and input readers. Only
// bound the history shown in Console. A few MiB of short lines can
// overflow a JS call if the batch is passed as individual arguments.
export const MAX_LOG_LINES = 8_000

export function appendLog<T>(history: T[], batch: T[], reset: boolean) {
  const replace = reset || batch.length >= MAX_LOG_LINES
  if (replace) history.length = 0
  const added = batch.length > MAX_LOG_LINES ? batch.slice(-MAX_LOG_LINES) : batch
  const excess = history.length + added.length - MAX_LOG_LINES
  const expired = excess > 0 ? history.splice(0, excess) : []
  for (const row of added) history.push(row)
  return { replace, added, expired }
}
