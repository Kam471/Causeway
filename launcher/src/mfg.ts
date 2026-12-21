// Pure helpers for the external MFG Unlocker DLL controls (Settings > Add-ons).
export interface MfgInfo {
  installed: string[]
  downloadLabel?: string
}

export const MFG_DOWNLOAD_LABEL = 'Download MFG-Unlocker 1.7.3'

export function mfgInstalled(info?: MfgInfo | null): string[] {
  return info?.installed ?? []
}

export function mfgLabel(info?: MfgInfo | null): string {
  return info?.downloadLabel || MFG_DOWNLOAD_LABEL
}

export function mfgStatus(files: readonly string[]): string {
  return files.length ? 'Installed: ' + files.map(n => 'bin\\mfg\\' + n).join(', ') : 'Not installed in bin\\mfg.'
}

export function mfgWarning(files: readonly string[]): string {
  return files.length > 1 ? 'Two MFG proxies are installed. Keep one DLL to avoid loading both.' : ''
}
