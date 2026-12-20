export function copyName(name: string, profiles: { name: string }[]): string {
  const used = new Set(profiles.map(p => p.name.toLowerCase()))
  for (let n = 1; ; n++) {
    const suffix = ' copy' + (n > 1 ? ' ' + n : '')
    // Fit the HTML field's UTF-16 limit without cutting a surrogate pair.
    const stem = name.slice(0, 32 - suffix.length).replace(/[\ud800-\udbff]$/, '').trimEnd()
    const next = stem + suffix
    if (!used.has(next.toLowerCase())) return next
  }
}
