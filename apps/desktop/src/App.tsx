
import { useEffect, useState } from 'react';
import { api, LicenseStatus } from './api';

const PAGES = ['Overview','Explorer','Pools','Cluster','Mounts','Scanner','Analyzer','Sync','License','Settings / Updates','Dev Logs'] as const;
type Page = typeof PAGES[number];

export default function App() {
  const [page, setPage] = useState<Page>('Overview');
  const [lic, setLic] = useState<LicenseStatus | null>(null);
  const [key, setKey] = useState('');
  const [msg, setMsg] = useState('');
  const [logs, setLogs] = useState<string[]>([]);
  const [path, setPath] = useState('');
  const [analysis, setAnalysis] = useState<string>('');
  const [update, setUpdate] = useState<string>('');

  useEffect(() => { api.licenseStatus().then((v) => v && setLic(v)); }, []);
  const tier = lic?.tier ?? 'FREE (browser preview — jalankan di Tauri untuk status asli)';

  return (<div className="layout">
    <aside><h1>Zcus OmniDrive</h1><p className="ver">v0.2.0 · {String(tier)}</p>
      <nav>{PAGES.map(p => <button key={p} className={p===page?'active':''} onClick={()=>setPage(p)}>{p}</button>)}</nav>
      <p className="hint">Ringan: Tauri + Rust core, tanpa Electron. Cloud via rclone (40+ provider).</p></aside>
    <main>
      {page==='Overview' && <section><h2>Overview</h2><p>All-in-one: DrivePool + CloudDrive + Scanner (StableBit) dan Explorer + Cluster + Live Drive + Cloud Analyzer (Air tools). Tambahkan akun lewat <code>rclone config</code>, disk & pool lewat halaman Pools. Belum ada data yang ditampilkan di sini sampai kamu mengisinya — halaman ini tidak memakai data demo.</p></section>}
      {page==='Explorer' && <section><h2>Explorer — dual pane</h2><p>Panel kiri = sumber, panel kanan = tujuan. Transfer cloud-to-cloud berjalan lewat rclone tanpa buffer lokal. (Daftar file dimuat dari provider di versi desktop; preview browser menampilkan kerangkanya saja.)</p><div className="panes"><div className="pane">Sumber — pilih akun/folder</div><div className="pane">Tujuan — pilih akun/folder</div></div></section>}
      {page==='Pools' && <section><h2>Pools (DrivePool)</h2><p>Pool lokal: duplication x1/x2/x3, balancing, placement rules, hybrid pool (VIP). Free: maks 1 pool.</p></section>}
      {page==='Cluster' && <section><h2>Cluster (Air Cluster)</h2><p>Gabung banyak akun cloud jadi satu volume. Free: 1 cluster, maks 3 akun. Premium+: unlimited.</p></section>}
      {page==='Mounts' && <section><h2>Mounts (Air Live Drive)</h2><p>Mount nyata via <code>rclone mount</code> — WinFsp di Windows, FUSE di Linux/macOS, cache VFS full. Free: maks 1 mount aktif.</p></section>}
      {page==='Scanner' && <section><h2>Scanner (StableBit Scanner)</h2><p>SMART via smartctl, surface scan, suhu, evakuasi otomatis dari disk rusak.</p></section>}
      {page==='Analyzer' && <section><h2>Analyzer (Air Cloud Analyzer)</h2><input placeholder="Path folder lokal" value={path} onChange={e=>setPath(e.target.value)}/><button onClick={async()=>{ const r = await api.analyzePath(path); setAnalysis(r ?? 'Hanya tersedia di aplikasi Tauri.'); }}>Analyze</button><pre>{analysis}</pre><p>Free: read-only. Premium+: cleanup / hapus dari analyzer.</p></section>}
      {page==='Sync' && <section><h2>Sync & Scheduler</h2><p>Mode Mirror / Bidirectional / Backup, conflict rule, jadwal cron 5-field dijalankan daemon (<code>omnidrive daemon</code>). Scheduler = Premium+.</p></section>}
      {page==='License' && <section><h2>License</h2><p>Tier aktif: <b>{String(tier)}</b> · Sumber: {lic?.source ?? '-'}</p><p>Free (trial 14 hari rasa Premium) · Premium · VIP (5 device, hybrid, remote, priority updates) · Dev (semua + logs).</p><input placeholder="OMNI-TIER-EXPIRY-DEVICES-SIG" value={key} onChange={e=>setKey(e.target.value)}/><button onClick={async()=>{ const r = await api.activateLicense(key); setMsg(r ?? 'Aktivasi hanya di aplikasi Tauri.'); }}>Activate</button><p>{msg}</p></section>}
      {page==='Settings / Updates' && <section><h2>Settings / Updates</h2><p>Update dicek otomatis tiap startup + manual di sini (alur lengkap: UPDATE.md). VIP/Dev mendapat channel priority/beta.</p><button onClick={async()=>{ const r = await api.checkUpdate(); setUpdate(r ?? 'Cek update hanya di aplikasi Tauri.'); }}>Check for updates</button><pre>{update}</pre></section>}
      {page==='Dev Logs' && <section><h2>Dev Logs (Dev tier only)</h2><button onClick={async()=>{ const r = await api.listLogs(100); setLogs(r ?? []); }}>Load logs</button>{logs.length===0 ? <p>Tidak ada log / tier bukan Dev. Full logs memang khusus Dev sesuai desain lisensi.</p> : <pre>{logs.join('\n')}</pre>}</section>}
    </main></div>);
}
