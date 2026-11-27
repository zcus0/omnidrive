import { useEffect, useMemo, useState } from 'react';
import { api, AppInfo } from './api';
import { ToastProvider, useToast } from './components/ui';
import { ThemeProvider } from './components/theme';
import {
  IconAnalyzer,
  IconCluster,
  IconDashboard,
  IconExplorer,
  IconLicense,
  IconLogs,
  IconLogo,
  IconMount,
  IconPool,
  IconRefresh,
  IconScanner,
  IconSettings,
  IconShield,
  IconSync,
  IconWarning,
} from './components/icons';
import Dashboard from './pages/Dashboard';
import Pools from './pages/Pools';
import Explorer from './pages/Explorer';
import Cluster from './pages/Cluster';
import Mounts from './pages/Mounts';
import Scanner from './pages/Scanner';
import Analyzer from './pages/Analyzer';
import Sync from './pages/Sync';
import License from './pages/License';
import Settings from './pages/Settings';
import Logs from './pages/Logs';

type PageId =
  | 'Dashboard'
  | 'Pools'
  | 'Explorer'
  | 'Cluster'
  | 'Mounts'
  | 'Scanner'
  | 'Analyzer'
  | 'Sync'
  | 'License'
  | 'Settings'
  | 'Logs';

const NAV: { group: string; items: { id: PageId; label: string; icon: any }[] }[] = [
  {
    group: 'Utama',
    items: [{ id: 'Dashboard', label: 'Dashboard', icon: IconDashboard }],
  },
  {
    group: 'Storage',
    items: [
      { id: 'Pools', label: 'Pools', icon: IconPool },
      { id: 'Explorer', label: 'Explorer', icon: IconExplorer },
      { id: 'Cluster', label: 'Cluster', icon: IconCluster },
      { id: 'Mounts', label: 'Mounts', icon: IconMount },
    ],
  },
  {
    group: 'Tools',
    items: [
      { id: 'Scanner', label: 'Scanner', icon: IconScanner },
      { id: 'Analyzer', label: 'Analyzer', icon: IconAnalyzer },
      { id: 'Sync', label: 'Sync', icon: IconSync },
    ],
  },
  {
    group: 'Aplikasi',
    items: [
      { id: 'License', label: 'License', icon: IconLicense },
      { id: 'Settings', label: 'Settings', icon: IconSettings },
      { id: 'Logs', label: 'Dev Logs', icon: IconLogs },
    ],
  },
];

const TITLES: Record<PageId, { title: string; sub: string }> = {
  Dashboard: { title: 'Dashboard', sub: 'Kondisi storage Anda saat ini' },
  Pools: { title: 'Pools', sub: 'Volume gabungan dengan duplikasi' },
  Explorer: { title: 'Explorer', sub: 'Transfer antar sumber' },
  Cluster: { title: 'Cluster', sub: 'Volume gabungan multi-member' },
  Mounts: { title: 'Mounts', sub: 'Drive virtual tanpa driver tambahan' },
  Scanner: { title: 'Scanner', sub: 'SMART, surface scan, evakuasi' },
  Analyzer: { title: 'Analyzer', sub: 'Penggunaan storage & duplikat' },
  Sync: { title: 'Sync', sub: 'Job sinkronisasi & jadwal' },
  License: { title: 'License', sub: 'Tier, fitur, aktivasi' },
  Settings: { title: 'Settings', sub: 'Diagnose & pembaruan' },
  Logs: { title: 'Dev Logs', sub: 'Log aplikasi (tier Dev)' },
};

function Shell() {
  const [page, setPage] = useState<PageId>('Dashboard');
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [browserMode, setBrowserMode] = useState(false);
  const { push } = useToast();

  const loadInfo = async () => {
    try {
      setInfo(await api.appInfo());
    } catch (e) {
      setBrowserMode(true);
      push('err', e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    loadInfo();
  }, []);

  const tier = info?.tier ?? 'FREE';
  const tierClass = tier === 'VIP' || tier === 'DEV' ? 'gold' : tier === 'FREE' ? 'free' : '';

  const content = useMemo(() => {
    switch (page) {
      case 'Dashboard':
        return <Dashboard onNavigate={(p) => setPage(p as PageId)} />;
      case 'Pools':
        return <Pools />;
      case 'Explorer':
        return <Explorer />;
      case 'Cluster':
        return <Cluster />;
      case 'Mounts':
        return <Mounts />;
      case 'Scanner':
        return <Scanner />;
      case 'Analyzer':
        return <Analyzer />;
      case 'Sync':
        return <Sync />;
      case 'License':
        return <License />;
      case 'Settings':
        return <Settings />;
      case 'Logs':
        return <Logs />;
    }
  }, [page]);

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark">
            <IconLogo size={19} />
          </div>
          <div className="brand-text">
            <b>OmniDrive</b>
            <span>v{info?.version ?? '0.3.2'} · all-in-one storage</span>
          </div>
        </div>

        <nav className="nav">
          {NAV.map((g) => (
            <div className="nav-group" key={g.group}>
              <div className="nav-group-title">{g.group}</div>
              {g.items.map((it) => {
                const I = it.icon;
                return (
                  <button
                    key={it.id}
                    className={`nav-item ${page === it.id ? 'active' : ''}`}
                    onClick={() => setPage(it.id)}
                  >
                    <I className="ico" />
                    <span className="label">{it.label}</span>
                  </button>
                );
              })}
            </div>
          ))}
        </nav>

        <div className="sidebar-foot">
          <span className={`tier-chip ${tierClass}`}>
            <IconShield size={12} /> {tier}
          </span>
          <div className="card-sub tier-note">
            {info?.source === 'trial'
              ? 'Masa trial aktif — semua fitur Premium terbuka.'
              : tier === 'FREE'
                ? 'Tier Free: 1 pool, 1 mount, analyzer read-only.'
                : 'Semua fitur aktif.'}
          </div>
        </div>
      </aside>

      <header className="topbar">
        <div>
          <h1>{TITLES[page].title}</h1>
        </div>
        <div className="sub">{TITLES[page].sub}</div>
        <div className="topbar-spacer" />
        {browserMode && (
          <span className="badge warn">
            <IconWarning size={12} /> Preview browser — data tidak tersedia
          </span>
        )}
        <button className="btn ghost" onClick={loadInfo} title="Muat ulang status">
          <IconRefresh />
        </button>
      </header>

      <main className="main">{content}</main>
    </div>
  );
}

export default function App() {
  return (
    <ThemeProvider>
      <ToastProvider>
        <Shell />
      </ToastProvider>
    </ThemeProvider>
  );
}
