import { useEffect, useState } from 'react';
import { api, bytes, DiskRow, Pool } from '../api';
import { Badge, Card, Empty, Field, Progress, Stat, useAction, useToast } from '../components/ui';
import { IconRefresh, IconScanner, IconWarning } from '../components/icons';
import { pickFolder } from '../pick';

export default function Scanner() {
  const [disks, setDisks] = useState<DiskRow[]>([]);
  const [pools, setPools] = useState<Pool[]>([]);
  const [smartctl, setSmartctl] = useState<boolean | null>(null);
  const [scanPath, setScanPath] = useState('');
  const [throttle, setThrottle] = useState(0);
  const [task, setTask] = useState<string | null>(null);
  const [progress, setProgress] = useState<any>(null);
  const [result, setResult] = useState<any>(null);
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    try {
      setDisks(await api.scannerDisks());
      setPools(await api.poolList());
      const info = await api.appInfo();
      setSmartctl(info.smartctl_available);
    } catch (e) {
      push('err', e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    load();
  }, []);

  useEffect(() => {
    if (!task) return;
    const t = setInterval(async () => {
      try {
        const p = await api.scannerProgress(task);
        setProgress(p);
        if (p.finished) {
          setResult(p.result);
          clearInterval(t);
          setTask(null);
        }
      } catch {
        clearInterval(t);
        setTask(null);
      }
    }, 700);
    return () => clearInterval(t);
  }, [task]);

  const startScan = async () => {
    if (!scanPath.trim()) {
      push('err', 'Pilih folder yang ingin diuji');
      return;
    }
    try {
      const r = await api.scannerSurfaceStart(scanPath.trim(), throttle);
      setTask(r.task);
      setResult(null);
    } catch (e) {
      push('err', e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <>
      <div className="page-head">
        <div>
          <h2>Scanner — kesehatan disk</h2>
          <p>
            Pantau SMART, jalankan surface scan (uji baca seluruh file) dan evakuasi file dari disk yang
            suspected rusak sebelum data hilang.
          </p>
        </div>
        <div className="actions">
          <button className="btn" onClick={load}>
            <IconRefresh /> Segarkan
          </button>
        </div>
      </div>

      {smartctl === false && (
        <div className="alert warn" style={{ marginBottom: 14 }}>
          <IconWarning />
          <div>
            <b>smartctl tidak terpasang.</b> Data SMART (temperatur, health, jam nyala) tidak bisa dibaca. Surface
            scan dan evakuasi tetap berfungsi penuh. Pasang smartmontools bila ingin data SMART.
          </div>
        </div>
      )}

      <div className="grid cols-3" style={{ marginBottom: 14 }}>
        <Stat label="Drive terdeteksi" value={disks.length} />
        <Stat
          label="Total kapasitas"
          value={bytes(disks.reduce((s, d) => s + d.total_bytes, 0))}
          tone="accent"
        />
        <Stat
          label="Total bebas"
          value={bytes(disks.reduce((s, d) => s + d.free_bytes, 0))}
          tone="green"
        />
      </div>

      <Card title="Drive & SMART">
        {disks.length === 0 ? (
          <Empty title="Tidak ada drive terdeteksi" icon={<IconScanner size={26} />} />
        ) : (
          <table className="tbl">
            <thead>
              <tr>
                <th>Volume</th>
                <th>Model</th>
                <th className="num">Suhu</th>
                <th className="num">Jam nyala</th>
                <th>SMART</th>
                <th style={{ width: 180 }}>Kapasitas</th>
                <th className="num">Bebas</th>
              </tr>
            </thead>
            <tbody>
              {disks.map((d) => (
                <tr key={d.id}>
                  <td>
                    <b>{d.label}</b>
                    <div className="muted mono">{d.path}</div>
                  </td>
                  <td>{d.smart.model ?? <span className="muted">—</span>}</td>
                  <td className="num">
                    {d.smart.temperature_c != null ? `${d.smart.temperature_c}°C` : <span className="muted">—</span>}
                  </td>
                  <td className="num">
                    {d.smart.power_on_hours != null ? `${d.smart.power_on_hours} jam` : <span className="muted">—</span>}
                  </td>
                  <td>
                    {!d.smart.raw_available ? (
                      <Badge>Tidak tersedia</Badge>
                    ) : d.smart.healthy === true ? (
                      <Badge tone="ok">Sehat</Badge>
                    ) : d.smart.healthy === false ? (
                      <Badge tone="err">Gagal</Badge>
                    ) : (
                      <Badge tone="warn">Tidak diketahui</Badge>
                    )}
                  </td>
                  <td>
                    <div className="usage-line">
                      <Progress percent={d.total_bytes ? (d.used_bytes / d.total_bytes) * 100 : 0} />
                      <span style={{ width: 44, textAlign: 'right' }}>
                        {d.total_bytes ? Math.round((d.used_bytes / d.total_bytes) * 100) : 0}%
                      </span>
                    </div>
                  </td>
                  <td className="num">{bytes(d.free_bytes)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>

      <Card title="Surface scan" className="" >
        <div className="card-body">
          <div style={{ display: 'flex', gap: 9, flexWrap: 'wrap', alignItems: 'flex-end' }}>
            <div style={{ flex: 1, minWidth: 280 }}>
              <Field label="Folder yang diuji">
                <div style={{ display: 'flex', gap: 7 }}>
                  <input
                    type="text"
                    value={scanPath}
                    onChange={(e) => setScanPath(e.target.value)}
                    placeholder="D:\Media atau folder pool"
                  />
                  <button
                    className="btn"
                    onClick={async () => {
                      const picked = await pickFolder('Pilih folder untuk surface scan');
                      if (picked) setScanPath(picked);
                    }}
                  >
                    <IconScanner size={14} />
                  </button>
                </div>
              </Field>
            </div>
            <div style={{ width: 180 }}>
              <Field label="Throttle (KB/s)" hint="0 = kecepatan penuh">
                <input
                  type="number"
                  value={throttle}
                  onChange={(e) => setThrottle(Number(e.target.value))}
                />
              </Field>
            </div>
            <button className="btn primary" onClick={startScan} disabled={!!task}>
              {task ? 'Scanning…' : 'Mulai scan'}
            </button>
          </div>

          {progress && (
            <div style={{ marginTop: 12 }}>
              <div className="usage-line">
                <Progress percent={progress.percent ?? 0} />
                <span style={{ width: 90, textAlign: 'right' }}>
                  {progress.done}/{progress.total || '?'} file
                </span>
              </div>
              {progress.error && <div className="card-sub" style={{ color: 'var(--red)' }}>{progress.error}</div>}
            </div>
          )}

          {result && (
            <div style={{ marginTop: 14 }}>
              <div className="grid cols-3">
                <Stat label="File diperiksa" value={result.files_checked} />
                <Stat label="Byte dibaca" value={bytes(result.bytes_checked)} tone="accent" />
                <Stat
                  label="File bermasalah"
                  value={result.bad_files?.length ?? 0}
                  tone={result.bad_files?.length ? 'red' : 'green'}
                />
              </div>
              {result.bad_files?.length > 0 && (
                <div className="path" style={{ marginTop: 10 }}>
                  {result.bad_files.slice(0, 20).join(', ')}
                </div>
              )}
            </div>
          )}
        </div>
      </Card>

      <Card title="Evakuasi dari disk rusak" subtitle="Salin file yang hanya ada di disk bermasalah ke disk sehat, lalu tandai disk tersebut rusak.">
        {pools.length === 0 ? (
          <Empty title="Belum ada pool" hint="Evakuasi bekerja pada disk anggota pool." />
        ) : (
          <table className="tbl">
            <thead>
              <tr>
                <th>Pool</th>
                <th>Disk</th>
                <th>Status</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {pools.flatMap((p) =>
                p.disks.map((d) => (
                  <tr key={`${p.id}-${d.id}`}>
                    <td>{p.name}</td>
                    <td>
                      {d.label} <span className="muted mono">{d.path}</span>
                    </td>
                    <td>{d.damaged ? <Badge tone="err">rusak</Badge> : <Badge tone="ok">sehat</Badge>}</td>
                    <td style={{ textAlign: 'right' }}>
                      <button
                        className="btn sm"
                        disabled={d.damaged || p.disks.length < 2}
                        onClick={async () => {
                          if (!window.confirm(`Evakuasi file dari disk ${d.label}?`)) return;
                          const r = await act(() => api.scannerEvacuate(p.id, d.id));
                          if (r) {
                            push('ok', `${(r as any).moved} file dipindahkan ke disk sehat`);
                            load();
                          }
                        }}
                      >
                        Evakuasi
                      </button>
                    </td>
                  </tr>
                )),
              )}
            </tbody>
          </table>
        )}
      </Card>
    </>
  );
}
