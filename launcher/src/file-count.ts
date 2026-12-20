// Coalesce overlapping native directory walks, even across a refresh.
// An invalidation clears the last result immediately. A walk already in
// flight can finish, but only the newest generation can reach the UI.
export class FileCount<T> {
  value?: T
  private revision = 0
  private pending?: Promise<void>
  private again = false
  private failed = false

  private readonly scan: () => Promise<T>
  private readonly visible: () => boolean
  private readonly paint: () => void
  constructor(scan: () => Promise<T>, visible: () => boolean, paint: () => void) {
    this.scan = scan
    this.visible = visible
    this.paint = paint
  }

  get busy(): boolean { return !!this.pending }

  invalidate(): void {
    this.revision++
    this.value = undefined
    this.failed = false
    this.again = false
  }

  get hint(): string {
    if (this.busy) return 'Counting files…'
    if (this.failed) return 'Could not measure. Try again.'
    return 'Not measured yet.'
  }

  read(force = false): Promise<void> {
    if (force) this.invalidate()
    if (!this.visible() || this.value !== undefined) return Promise.resolve()
    if (this.pending) {
      this.again = true
      return this.pending
    }
    this.pending = Promise.resolve().then(() => this.run())
    this.paint()
    return this.pending
  }

  private async run(): Promise<void> {
    try {
      while (this.visible()) {
        this.again = false
        const ticket = this.revision
        let result: T | undefined
        try {
          result = await this.scan()
        } catch {
          result = undefined
        }
        if (ticket === this.revision) {
          this.value = result
          this.failed = result === undefined
          return
        }
        if (!this.again) return
      }
    } finally {
      this.pending = undefined
      this.paint()
    }
  }
}
