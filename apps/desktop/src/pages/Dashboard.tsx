import { useEffect, useState } from 'react';
import { api, bytes, Dashboard as DashboardData, Pool } from '../api';
import { Badge, Card, Empty, Progress, Stat, useAction, useToast } from '../components/ui';
import { IconPool, IconMount, IconWarning, IconCheck, IconRefresh } from '../components/icons';

export default function Dashboard({ onNavigate }: { onNavigate: (page: string) => void }) {
  const [data, setData] = useState<DashboardData | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    setBusy(true);
    setError(null);
    try {
      setData(await api.dashboard());
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    load();
  }, []);

  if (!data) {
    return (
      <Card title={error ? 'Data tidak tersedia' : 'Memuat dasbor…'}>
        {error ? (
          <Empty
            title="Preview browser / backend belum siap"
            hint={error + ' — jalankan aplikasi desktop OmniDrive (bukan preview browser) untuk melihat data nyata.'}
            icon={<IconWarning size={26} />}
          />
        ) : (
          <p className="card-sub">Mengambil status pool, kapasitas dan mount.</p>
        )}
      </Card>
    );
  }

  const usedPct = data.capacity_bytes > 0 ? (data.used_bytes / data.capacity_bytes) * 100 : 0;
  const health = data.degraded_files === 0 ? 'ok' : data.degraded_files > 5 ? 'err' : 'warn';

  return (
    <>
      <div className="page-head">
        <div>
          <h2>Dashboard</h2>
          <p>Ringkasan seluruh penyimpanan yang dikelola OmniDrive: pool lokal, mount drive dan kondisi kesehatan data.</p>
        </div>
        <div className="actions">
          <button className="btn" onClick={load} disabled={busy}>
            <IconRefresh className={busy ? 'spin' : undefined} /> Segarkan
          </button>
          <button className="btn primary" onClick={() => onNavigate('Pools')}>
            <IconPool /> Kelola Pool
          </button>
        </div>
      </div>

      <div className="grid cols-4" style={{ marginBottom: 16 }}>
        <Stat label="Total Kapasitas" value={bytes(data.capacity_bytes)} hint={`${data.pool_count} pool aktif`} />
        <Stat
          label="Terpakai"
          value={bytes(data.used_bytes)}
          hint={`${usedPct.toFixed(1)}% dari kapasitas`}
          tone="accent"
        />
        <Stat label="Bebas" value={bytes(data.free_bytes)} hint="Kapasitas yang masih bisa dipakai" tone="green" />
        <Stat
          label="Kondisi Data"
          value={data.degraded_files === 0 ? 'Aman' : `${data.degraded_files} bermasalah`}
          hint={`${data.file_count.toLocaleString()} file terlindungi`}
          tone={health === 'ok' ? 'green' : health === 'warn' ? 'amber' : 'red'}
        />
      </div>

      {data.alerts.length > 0 && (
        <Card title="Peringatan" className="" >
          <div style={{ display: 'flex', flexDirection: 'column', gap: 9 }}>
            {data.alerts.map((a, i) => (
              <div key={i} className={`alert ${a.level === 'error' ? 'err' : 'warn'}`}>
                <IconWarning />
                <div>{a.title}</div>
                <div className="actions">
                  <button className="btn sm" onClick={() => onNavigate(a.action === 'scanner' ? 'Scanner' : 'Pools')}>
                    Tinjau
                  </button>
                </div>
              </div>
            ))}
          </div>
        </Card>
      )}

      <div className="split" style={{ marginTop: 14 }}>
        <Card title="Pool" subtitle={`${data.pools.length} pool`} bodyClass="">
          <div style={{ padding: 8 }}>
            {data.pools.length === 0 && (
              <Empty
                title="Belum ada pool"
                hint="Buat pool untuk menggabungkan beberapa disk/folder menjadi satu volume dengan duplikasi."
                icon={<IconPool size={26} />}
              />
            )}
            {data.pools.map((p: Pool) => (
              <PoolRow key={p.id} pool={p} onNavigate={onNavigate} act={act} />
            ))}
          </div>
        </Card>

        <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
          <Card
            title="Drive & Mount"
            subtitle={data.mounts.length ? `${data.mounts.length} drive ter-mount` : 'Belum ada drive virtual'}
            actions={
              <button className="btn sm" onClick={() => onNavigate('Mounts')}>
                <IconMount /> Kelola
              </button>
            }
          >
            {data.mounts.length === 0 ? (
              <Empty
                title="Belum ada drive virtual"
                hint="Mount folder atau pool sebagai drive letter (Z:, Y: …) tanpa memasang aplikasi pihak ketiga."
                icon={<IconMount size={24} />}
              />
            ) : (
              <table className="tbl">
                <thead>
                  <tr>
                    <th>Drive</th>
                    <th>Target</th>
                    <th className="num">Jenis</th>
                  </tr>
                </thead>
                <tbody>
                  {data.mounts.map((m) => (
                    <tr key={m.id}>
                      <td>
                        <b>{m.letter}:</b>
                      </td>
                      <td className="path">{m.target}</td>
                      <td className="num">
                        <Badge tone="info">{m.kind}</Badge>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </Card>

          <Card title="Mulai cepat">
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
              <button className="btn" onClick={() => onNavigate('Pools')}>
                <IconPool /> Buat pool dengan duplikasi
              </button>
              <button className="btn" onClick={() => onNavigate('Explorer')}>
                Buka Explorer dual-pane
              </button>
              <button className="btn" onClick={() => onNavigate('Scanner')}>
                Periksa kesehatan disk
              </button>
              <button className="btn" onClick={() => onNavigate('Analyzer')}>
                Analisis penggunaan storage
              </button>
            </div>
            <p className="card-sub" style={{ marginTop: 10 }}>
              Semua fitur inti berjalan lokal di dalam aplikasi — tidak ada driver kernel atau aplikasi pihak
              ketiga yang wajib dipasang.
            </p>
          </Card>
        </div>
      </div>
    </>
  );
}

function PoolRow({
  pool,
  onNavigate,
  act,
}: {
  pool: Pool;
  onNavigate: (p: string) => void;
  act: <T,>(fn: () => Promise<T>, ok?: string) => Promise<T | null>;
}) {
  const s = pool.stats;
  const pct = s.capacity_bytes > 0 ? (s.stored_bytes / s.capacity_bytes) * 100 : 0;
  return (
    <div className="list-item" onClick={() => onNavigate('Pools')}>
      <div style={{ flex: 1, minWidth: 0 }}>
        <div className="name">
          {pool.name} <Badge tone="info">x{pool.duplication}</Badge>{' '}
          {s.degraded_files > 0 && <Badge tone="warn">{s.degraded_files} degraded</Badge>}
        </div>
        <div className="sub">
          {s.total_disks} disk · {s.file_count} file · {bytes(s.stored_bytes)} / {bytes(s.capacity_bytes)}
        </div>
        <div style={{ marginTop: 7 }}>
          <Progress percent={pct} />
        </div>
      </div>
      <button
        className="btn sm"
        onClick={(e) => {
          e.stopPropagation();
          onNavigate('Pools');
        }}
        title="Buka(pool) untuk verifikasi"
      >
        <IconCheck /> Kelola
      </button>
    </div>
  );
}
