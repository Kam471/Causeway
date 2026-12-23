declare module '*/tools/macos/comparison.mjs' {
  export type Row = { group: string, label: string, left: string, right: string }
  export type Comparison = { notes: string[], rows: Row[], footer: string[] }
  export function comparison(left: unknown, right: unknown): Comparison
  export function filterFacts(stage: string, raw: unknown): Record<string, boolean | string | number>
}
