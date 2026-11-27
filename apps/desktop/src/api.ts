// Typed bridge to the Tauri command layer.
// In a plain browser preview every call fails with a clear message instead of
// showing fake data.

export async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T | null> {
  try {
    const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
    if (!w.__TAURI_INTERNALS__) return null; // running in a plain browser preview
    const { invoke: tauriInvoke } = await import('@tauri-apps/api/core');
    return await tauriInvoke<T>(cmd, args);
  } catch (e) {
    console.warn('invoke failed', cmd, e);
    throw e instanceof Error ? e : new Error(String(e));
  }
}

async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const r = await invoke<T>(cmd, args);
  if (r === null) throw new Error('Fitur ini hanya tersedia di aplikasi desktop OmniDrive.');
  return r;
}

export type Tier = 'FREE' | 'TRIAL' | 'PREMIUM' | 'VIP' | 'DEV';
export type SourceKind = 'Local' | 'Pool' | 'Remote';

export interface Features {
  encryption: boolean;
  scheduler: boolean;
  sync_full: boolean;
  analyzer_write: boolean;
  hybrid_pool: boolean;
  remote_control: boolean;
  logs: boolean;
  priority_updates: boolean;
}

export interface Limits {
  max_accounts_per_provider: number | null;
  max_simultaneous_transfers: number | null;
  max_pools: number | null;
  max_clusters: number | null;
  max_accounts_per_cluster: number | null;
  max_mounts: number | null;
  max_devices: number | null;
  analyzer_read_only: boolean;
}

export interface AppInfo {
  version: string;
  data_dir: string;
  os: string;
  arch: string;
  tier: Tier;
  source: string;
  expiry_unix: number;
  device_limit: number;
  features: Features;
  limits: Limits;
  rclone_available: boolean;
  smartctl_available: boolean;
  mount_backend: string;
}

export interface PoolDisk {
  id: string;
  label: string;
  path: string;
  damaged: boolean;
  read_only: boolean;
  offline: boolean;
  total_bytes: number;
  free_bytes: number;
  used_bytes: number;
  used_pct: number;
  pool_bytes: number;
  quota_pct: number;
  quota_bytes: number;
  quota_limit_bytes: number;
  over_quota: boolean;
}

export interface FolderRule {
  prefix: string;
  duplication: number;
}

export interface PlacementRule {
  pattern: string;
  disk_ids: string[];
  min_size: number;
  max_size: number;
}

export interface PoolStats {
  file_count: number;
  unique_bytes: number;
  stored_bytes: number;
  capacity_bytes: number;
  free_bytes: number;
  degraded_files: number;
  healthy_disks: number;
  total_disks: number;
}

export interface Pool {
  id: string;
  name: string;
  duplication: number;
  rules: PlacementRule[];
  folder_rules: FolderRule[];
  created_unix: number;
  disks: PoolDisk[];
  stats: PoolStats;
}

export interface PoolFile {
  path: string;
  size: number;
  modified_unix: number | null;
  copies: string[];
  degraded: boolean;
}

export interface MountRecord {
  id: string;
  letter: string;
  label: string;
  target: string;
  kind: 'Folder' | 'PoolView' | 'MemberDisk';
  pool_id: string | null;
  created_unix: number;
}

export interface Source {
  id: string;
  name: string;
  kind: SourceKind;
  target: string;
  pool_id: string | null;
  read_only: boolean;
}

export interface Entry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  modified_unix: number | null;
  copies: string[];
  degraded: boolean;
}

export interface Alert {
  level: 'info' | 'warn' | 'error';
  title: string;
  action: string;
}

export interface Dashboard {
  capacity_bytes: number;
  used_bytes: number;
  free_bytes: number;
  file_count: number;
  degraded_files: number;
  pool_count: number;
  pools: Pool[];
  mounts: MountRecord[];
  alerts: Alert[];
}

export interface DiskRow {
  id: string;
  label: string;
  path: string;
  total_bytes: number;
  free_bytes: number;
  used_bytes: number;
  smart: {
    model: string | null;
    serial: string | null;
    temperature_c: number | null;
    power_on_hours: number | null;
    healthy: boolean | null;
    raw_available: boolean;
  };
}

export interface VerifyReport {
  checked: number;
  healthy: number;
  missing_copies: number;
  size_mismatch: number;
  degraded: string[];
  mismatched: string[];
}

export interface ClusterMember {
  id: string;
  label: string;
  target: string;
  kind: SourceKind;
}

export interface Cluster {
  id: string;
  name: string;
  redundancy: number;
  members: ClusterMember[];
  capacity_bytes: number;
}

export interface AnalyzerResult {
  total_bytes: number;
  file_count: number;
  by_ext: Record<string, number>;
  by_category: Record<string, number>;
  by_month: Record<string, number>;
  largest: { path: string; size: number; ext: string }[];
  duplicates: { size: number; count: number; files: string[] }[];
  reclaimable_bytes: number;
}

export interface SyncJob {
  name: string;
  source: string;
  dest: string;
  mode: 'Mirror' | 'Bidirectional' | 'Backup';
  conflict: 'NewestWins' | 'SourceWins' | 'KeepBoth';
  schedule_cron: string | null;
  enabled: boolean;
  last_run_unix: number | null;
  last_result: string | null;
}

export interface HistoryEntry {
  job: string;
  ran_unix: number;
  ok: boolean;
  copied: number;
  deleted: number;
  skipped: number;
  conflicts: number;
  bytes: number;
  message: string;
}

export interface CopyReport {
  files: number;
  bytes: number;
  skipped: number;
  errors: string[];
}

export const api = {
  appInfo: () => call<AppInfo>('app_info'),
  dashboard: () => call<Dashboard>('dashboard'),

  poolList: () => call<Pool[]>('pool_list'),
  poolGet: (poolId: string) => call<Pool>('pool_get', { poolId }),
  poolCreate: (name: string, disks: { id: string; label: string; path: string }[], duplication: number) =>
    call<Pool>('pool_create', { name, disks, duplication }),
  poolDelete: (poolId: string) => call<unknown>('pool_delete', { poolId }),
  poolAddDisk: (poolId: string, diskId: string, label: string, path: string) =>
    call<Pool>('pool_add_disk', { poolId, diskId, label, path }),
  poolRemoveDisk: (poolId: string, diskId: string, migrate = true) =>
    call<{ pool: Pool; moved: number }>('pool_remove_disk', { poolId, diskId, migrate }),
  poolSetQuota: (poolId: string, diskId: string, quotaPct: number, quotaBytes: number) =>
    call<Pool>('pool_set_quota', { poolId, diskId, quotaPct, quotaBytes }),
  poolMigrateDisk: (poolId: string, diskId: string) => call<{ moved: number }>('pool_migrate_disk', { poolId, diskId }),
  poolMountMerged: (poolId: string, letter: string) => call<MountRecord>('pool_mount_merged', { poolId, letter }),
  poolUnmountMerged: (letter: string) => call<unknown>('pool_unmount_merged', { letter }),
  winfspStatus: () => call<{ installed: boolean }>('winfsp_status'),
  winfspInstall: () => call<{ installed: boolean }>('winfsp_install'),
  poolEnforceQuotas: (poolId: string) => call<{ moved: number }>('pool_enforce_quotas', { poolId }),
  poolSetFolderRules: (poolId: string, rules: FolderRule[]) => call<Pool>('pool_set_folder_rules', { poolId, rules }),
  poolRefreshHealth: (poolId: string) => call<{ pool: Pool; remounted: boolean }>('pool_refresh_health', { poolId }),
  poolSetDuplication: (poolId: string, duplication: number) =>
    call<Pool>('pool_set_duplication', { poolId, duplication }),
  poolSetRules: (poolId: string, rules: PlacementRule[]) => call<Pool>('pool_set_rules', { poolId, rules }),
  poolFiles: (poolId: string, prefix = '') => call<PoolFile[]>('pool_files', { poolId, prefix }),
  poolVerify: (poolId: string) => call<VerifyReport>('pool_verify', { poolId }),
  poolRepair: (poolId: string) => call<{ repaired: number }>('pool_repair', { poolId }),
  poolRebalance: (poolId: string) => call<{ moved: number }>('pool_rebalance', { poolId }),
  poolDeleteFile: (poolId: string, path: string) => call<{ removed: number }>('pool_delete_file', { poolId, path }),
  poolImport: (poolId: string, srcPath: string, relPath?: string) =>
    call<{ path: string; copies: string[] }>('pool_import', { poolId, srcPath, relPath }),

  driveList: () => call<{ mounts: MountRecord[]; free_letters: string[]; system_letters: string[] }>('drive_list'),
  driveMount: (letter: string, path: string, label?: string) =>
    call<MountRecord>('drive_mount', { letter, path, label }),
  driveMountMember: (poolId: string, diskId: string, letter: string) =>
    call<MountRecord>('drive_mount_member', { poolId, diskId, letter }),
  driveUnmount: (letter: string) => call<unknown>('drive_unmount', { letter }),

  sourceList: () => call<Source[]>('source_list'),
  sourceAdd: (name: string, path: string) => call<Source>('source_add', { name, path }),
  sourceRemove: (sourceId: string) => call<unknown>('source_remove', { sourceId }),
  sourceDiscover: () => call<{ discovered: number }>('source_discover'),

  explorerList: (sourceId: string, path = '') => call<Entry[]>('explorer_list', { sourceId, path }),
  explorerMkdir: (sourceId: string, path: string, name: string) => call<unknown>('explorer_mkdir', { sourceId, path, name }),
  explorerDelete: (sourceId: string, path: string) => call<unknown>('explorer_delete', { sourceId, path }),
  explorerRename: (sourceId: string, from: string, to: string) => call<unknown>('explorer_rename', { sourceId, from, to }),
  explorerCopy: (srcSourceId: string, srcPath: string, dstSourceId: string, dstPath: string, moveFiles = false) =>
    call<CopyReport>('explorer_copy', { srcSourceId, srcPath, dstSourceId, dstPath, moveFiles }),

  clusterList: () => call<Cluster[]>('cluster_list'),
  clusterCreate: (name: string, redundancy: number) => call<Cluster>('cluster_create', { name, redundancy }),
  clusterAddMember: (clusterId: string, label: string, target: string, kind: SourceKind) =>
    call<Cluster>('cluster_add_member', { clusterId, label, target, kind }),
  clusterRemoveMember: (clusterId: string, memberId: string) => call<Cluster>('cluster_remove_member', { clusterId, memberId }),
  clusterDelete: (clusterId: string) => call<unknown>('cluster_delete', { clusterId }),

  scannerDisks: () => call<DiskRow[]>('scanner_disks'),
  scannerSurfaceStart: (path: string, throttle?: number) => call<{ task: string }>('scanner_surface_start', { path, throttleBytesPerSec: throttle }),
  scannerProgress: (task: string) => call<any>('scanner_progress', { task }),
  scannerSurface: (path: string, throttle?: number) => call<any>('scanner_surface', { path, throttleBytesPerSec: throttle }),
  scannerEvacuate: (poolId: string, diskId: string) => call<{ moved: number }>('scanner_evacuate', { poolId, diskId }),

  analyzerRun: (target: string, kind: 'local' | 'pool' | 'remote', withHash = true) =>
    call<AnalyzerResult>('analyzer_run', { target, kind, withHash }),
  analyzerRemoveDuplicates: (poolId: string) => call<{ removed: number }>('analyzer_remove_duplicates', { poolId }),
  analyzerRemoveDuplicatePaths: (poolId: string) =>
    call<{ removed: number; freed_bytes: number }>('analyzer_remove_duplicate_paths', { poolId }),

  syncList: () => call<SyncJob[]>('sync_list'),
  syncSave: (job: Partial<SyncJob>) => call<SyncJob>('sync_save', { job }),
  syncDelete: (name: string) => call<unknown>('sync_delete', { name }),
  syncRun: (name: string) => call<HistoryEntry>('sync_run', { name }),
  syncHistory: (n = 50) => call<HistoryEntry[]>('sync_history', { n }),

  licenseStatus: () => call<any>('license_status'),
  activateLicense: (key: string) => call<any>('activate_license', { key }),
  checkUpdate: () => call<any>('check_update'),
  listLogs: (n = 200) => call<string[]>('list_logs', { n }),
  rcloneProviders: () => call<ProviderInfo[]>('rclone_providers'),
  rcloneCreateRemote: (name: string, provider: string, params: Record<string, string>) =>
    call<{ created: string }>('rclone_create_remote', { name, provider, params }),
  rcloneAuthorizeStart: (provider: string) => call<{ task: string }>('rclone_authorize_start', { provider }),
  rcloneAuthorizeStatus: (task: string) => call<AuthStatus>('rclone_authorize_status', { task }),
  rcloneAuthorizeCancel: (task: string) => call<{ cancelled: boolean }>('rclone_authorize_cancel', { task }),
  openUrl: (url: string) => call<{ opened: string }>('open_url', { url }),
  rcloneRemotes: () => call<string[]>('rclone_remotes'),
  toolStatus: () => call<ToolStatus>('tool_status'),
};

export interface ProviderOption {
  name: string;
  help: string;
  default: string;
  type: string;
  required: boolean;
  advanced: boolean;
  is_password: boolean;
}

export interface ProviderInfo {
  name: string;
  description: string;
  oauth: boolean;
  options: ProviderOption[];
}

export interface AuthStatus {
  provider: string;
  url: string | null;
  token: string | null;
  done: boolean;
  error: string | null;
}

export interface ToolStatus {
  rclone: { available: boolean; path: string | null; source: string | null; config: string };
  smartctl: { available: boolean; path: string | null; source: string | null };
}

// ---------------------------------------------------------------- formatting

export function bytes(n: number | undefined | null): string {
  if (!n) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return i === 0 ? `${n} B` : `${v.toFixed(v >= 100 ? 0 : 1)} ${units[i]}`;
}

export function when(unix: number | null | undefined): string {
  if (!unix) return '—';
  const d = new Date(unix * 1000);
  return d.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

export function dateOnly(unix: number | null | undefined): string {
  if (!unix) return '—';
  return new Date(unix * 1000).toLocaleDateString(undefined, { dateStyle: 'medium' });
}
