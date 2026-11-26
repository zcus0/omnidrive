
// Thin Tauri bridge with browser fallback (empty data, no fake/demo data).
export async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T | null> {
  try {
    const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
    if (!w.__TAURI_INTERNALS__) return null; // running in a plain browser preview
    const { invoke: tauriInvoke } = await import('@tauri-apps/api/core');
    return await tauriInvoke<T>(cmd, args);
  } catch (e) { console.warn('invoke failed', cmd, e); return null; }
}
export interface LicenseStatus { tier: string; source: string; features: Record<string, boolean>; limits: Record<string, number | null>; }
export const api = {
  poolList: (dirs: string[]) => invoke<string>('pool_list', { dirs }),
  syncRun: (source: string, dest: string) => invoke<string>('sync_run', { source, dest }),
  analyzePath: (path: string) => invoke<string>('analyze_path', { path }),
  licenseStatus: () => invoke<LicenseStatus>('license_status'),
  activateLicense: (key: string) => invoke<string>('activate_license', { key }),
  checkUpdate: () => invoke<string>('check_update'),
  listLogs: (n: number) => invoke<string[]>('list_logs', { n }),
};
