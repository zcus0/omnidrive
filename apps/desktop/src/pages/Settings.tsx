import { useEffect, useState } from 'react';
import { api, AppInfo, ToolStatus } from '../api';
import { Badge, Card, Field, Stat, useAction, useToast } from '../components/ui';
import { IconRefresh, IconSettings, IconCheck, IconWarning } from '../components/icons';
import CloudAccountModal from '../components/CloudAccountModal';
import UpdatePanel from '../components/UpdatePanel';
import { ThemeChoice, useTheme } from '../components/theme';

const THEMES: { id: ThemeChoice; label: string }[] = [
  { id: 'system', label: 'Sistem' },
  { id: 'dark', label: 'Gelap' },
  { id: 'light', label: 'Terang' },
  { id: 'contrast', label: 'High contrast' },
];

export default function Settings() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [tools, setTools] = useState<ToolStatus | null>(null);
  const [remotes, setRemotes] = useState<string[]>([]);
  const [addingCloud, setAddingCloud] = useState(false);
  const [update, setUpdate] = useState<string>('');
  const { choice, setChoice } = useTheme();
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    try {
      setInfo(await api.appInfo());
      setTools(await api.toolStatus());
      setRemotes(await api.rcloneRemotes());
    } catch (e) {
      push('err', e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    load();
  }, []);

  return (
    <>
      <div className="page-head">
        <div>
          <h2>Settings &amp; Updates</h2>
          <p>Informasi aplikasi, lokasi data, diagnose komponen opsional, dan pemeriksaan pembaruan.</p>
        </div>
        <div className="actions">
          <button className="btn" onClick={load}>
            <IconRefresh /> Segarkan
          </button>
        </div>
      </div>

      <div className="grid cols-4" style={{ marginBottom: 14 }}>
        <Stat label="Versi" value={info?.version ?? '—'} />
        <Stat label="Platform" value={`${info?.os ?? '—'} / ${info?.arch ?? '—'}`} tone="accent" />
        <Stat label="Tier" value={info?.tier ?? '—'} tone={info?.tier === 'VIP' ? 'amber' : 'green'} />
        <Stat label="Data folder" value={<span style={{ fontSize: 13 }}>{info?.data_dir ?? '—'}</span>} />
      </div>

      <Card title="Komponen & diagnose">
        <table className="tbl">
          <thead>
            <tr>
              <th>Komponen</th>
              <th>Status</th>
              <th>Lokasi</th>
              <th>Keterangan</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <td>Pool engine</td>
              <td>
                <Badge tone="ok">Aktif</Badge>
              </td>
              <td className="path">di dalam aplikasi</td>
              <td className="muted">Duplikasi, balancing, verifikasi, perbaikan — semuanya bawaan.</td>
            </tr>
            <tr>
              <td>Drive mounting</td>
              <td>
                <Badge tone="ok">Aktif</Badge>
              </td>
              <td className="path">di dalam aplikasi</td>
              <td className="muted">{info?.mount_backend ?? '—'} — tanpa WinFsp/FUSE.</td>
            </tr>
            <tr>
              <td>Scanner surface</td>
              <td>
                <Badge tone="ok">Aktif</Badge>
              </td>
              <td className="path">di dalam aplikasi</td>
              <td className="muted">Uji baca file internal, tanpa tool eksternal.</td>
            </tr>
            <tr>
              <td>smartctl (SMART)</td>
              <td>
                {tools?.smartctl.available ? <Badge tone="ok">Tersedia</Badge> : <Badge tone="warn">Tidak ada</Badge>}
              </td>
              <td className="path">{tools?.smartctl.path ?? '—'}</td>
              <td className="muted">
                {tools?.smartctl.available
                  ? `Data SMART, temperatur, dan health disk tersedia (${tools.smartctl.source}).`
                  : 'smartmontools tidak ditemukan. Jalankan scripts/fetch-optional-tools.ps1 lalu build ulang installer.'}
              </td>
            </tr>
            <tr>
              <td>rclone (cloud)</td>
              <td>
                {tools?.rclone.available ? <Badge tone="ok">Tersedia</Badge> : <Badge tone="warn">Tidak ada</Badge>}
              </td>
              <td className="path">{tools?.rclone.path ?? '—'}</td>
              <td className="muted">
                {tools?.rclone.available
                  ? `Remote cloud dapat diakses & di-mount sebagai drive (${tools.rclone.source}).`
                  : 'rclone tidak ditemukan — jalankan scripts/fetch-optional-tools.ps1 lalu build ulang installer.'}
              </td>
            </tr>
          </tbody>
        </table>
      </Card>

      <Card
        title="Akun cloud"
        subtitle="Remote rclone disimpan di konfigurasi aplikasi sendiri — konfigurasi dilakukan lewat form di dalam app, tanpa terminal."
        actions={
          <button className="btn sm primary" onClick={() => setAddingCloud(true)}>
            Tambah akun cloud
          </button>
        }
      >
        {remotes.length === 0 ? (
          <p className="card-sub">
            Belum ada remote. Klik &quot;Tambah akun cloud&quot; untuk menghubungkan Google Drive, OneDrive, Dropbox,
            S3, WebDAV, dan 40+ provider lain.
          </p>
        ) : (
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
            {remotes.map((r) => (
              <Badge key={r} tone="info">
                {r}
              </Badge>
            ))}
          </div>
        )}
        {tools?.rclone.config && (
          <p className="card-sub" style={{ marginTop: 10 }}>
            Berkas konfigurasi: <span className="path">{tools.rclone.config}</span>
          </p>
        )}
      </Card>

      <Card title="Tampilan" subtitle="Tema gelap, terang, high-contrast, atau mengikuti pengaturan sistem.">
        <div className="theme-grid">
          {THEMES.map((t) => (
            <button
              key={t.id}
              className="btn"
              style={{ flexDirection: 'column', padding: 6, gap: 6, width: 92 }}
              onClick={() => setChoice(t.id)}
            >
              <span className={`theme-swatch sw-${t.id} ${choice === t.id ? 'on' : ''}`}>{''}</span>
              <span style={{ fontSize: 11 }}>{t.label}</span>
            </button>
          ))}
        </div>
        <p className="card-sub" style={{ marginTop: 10 }}>
          Pilihan disimpan di perangkat ini dan langsung berlaku pada semua halaman.
        </p>
      </Card>

      <UpdatePanel />

      <Card title="Tentang OmniDrive">
        <div className="card-body">
          <p className="card-sub" style={{ lineHeight: 1.7 }}>
            OmniDrive menyatukan DrivePool, CloudDrive, Scanner, Air Explorer, Air Cluster, Air Live Drive, dan
            Cloud Analyzer dalam satu aplikasi desktop ringan (Tauri + Rust). Semua engine inti berjalan lokal
            di dalam binary aplikasi: tidak ada driver kernel, tidak ada service terpisah, dan tidak ada
            aplikasi pihak ketiga yang wajib diinstalasi.
          </p>
          <div style={{ display: 'flex', gap: 8, marginTop: 10, flexWrap: 'wrap' }}>
            <Badge tone="ok">
              <IconCheck size={12} /> Tanpa instalasi tambahan
            </Badge>
            <Badge tone="info">Data tetap di mesin Anda</Badge>
            <Badge tone="violet">Cross-platform: Windows &amp; Linux</Badge>
          </div>
        </div>
      </Card>

      {addingCloud && (
        <CloudAccountModal
          onClose={() => setAddingCloud(false)}
          onSaved={load}
        />
      )}
    </>
  );
}
