import { useEffect, useState } from 'react';
import { api, HistoryEntry, SyncJob, when } from '../api';
import { Badge, Card, Empty, Field, Modal, Stat, useAction, useToast } from '../components/ui';
import { IconPlus, IconRefresh, IconSync, IconTrash } from '../components/icons';
import { pickFolder } from '../pick';

const MODES: SyncJob['mode'][] = ['Mirror', 'Bidirectional', 'Backup'];
const CONFLICTS: SyncJob['conflict'][] = ['NewestWins', 'SourceWins', 'KeepBoth'];

export default function Sync() {
  const [jobs, setJobs] = useState<SyncJob[]>([]);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [editing, setEditing] = useState<SyncJob | null>(null);
  const [creating, setCreating] = useState(false);
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    try {
      setJobs(await api.syncList());
      setHistory(await api.syncHistory(30));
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
          <h2>Sync &amp; Scheduler</h2>
          <p>
            Mirror, Bidirectional atau Backup dengan aturan konflik dan jadwal cron 5-field. Job tersimpan di
            aplikasi dan dijalankan daemon internal (<code>omnidrive daemon</code>).
          </p>
        </div>
        <div className="actions">
          <button className="btn" onClick={load}>
            <IconRefresh /> Segarkan
          </button>
          <button className="btn primary" onClick={() => setCreating(true)}>
            <IconPlus /> Job baru
          </button>
        </div>
      </div>

      <div className="grid cols-3" style={{ marginBottom: 14 }}>
        <Stat label="Job terdaftar" value={jobs.length} />
        <Stat label="Aktif" value={jobs.filter((j) => j.enabled).length} tone="accent" />
        <Stat
          label="Eksekusi terakhir"
          value={history[0] ? when(history[0].ran_unix) : '—'}
          tone={history[0]?.ok === false ? 'red' : 'green'}
        />
      </div>

      <Card title="Job">
        {jobs.length === 0 ? (
          <Empty
            title="Belum ada job"
            hint="Buat job untuk mencerminkan folder ke drive atau folder lain secara terjadwal."
            icon={<IconSync size={26} />}
          />
        ) : (
          <table className="tbl">
            <thead>
              <tr>
                <th>Nama</th>
                <th>Sumber</th>
                <th>Tujuan</th>
                <th>Mode</th>
                <th>Jadwal</th>
                <th>Status</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {jobs.map((j) => (
                <tr key={j.name}>
                  <td>
                    <b>{j.name}</b>
                  </td>
                  <td className="path">{j.source}</td>
                  <td className="path">{j.dest}</td>
                  <td>
                    <Badge tone="info">{j.mode}</Badge>
                  </td>
                  <td className="mono">{j.schedule_cron ?? '—'}</td>
                  <td>
                    {j.enabled ? <Badge tone="ok">aktif</Badge> : <Badge>nonaktif</Badge>}
                    {j.last_result && <div className="muted">{j.last_result}</div>}
                  </td>
                  <td style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>
                    <button
                      className="btn sm primary"
                      onClick={async () => {
                        const r = await act(() => api.syncRun(j.name));
                        if (r) {
                          push('ok', `Job ${j.name} selesai: ${(r as any).message}`);
                          load();
                        }
                      }}
                    >
                      Jalankan
                    </button>{' '}
                    <button className="btn sm" onClick={() => setEditing(j)}>
                      Ubah
                    </button>{' '}
                    <button
                      className="btn sm danger"
                      onClick={async () => {
                        if (!window.confirm(`Hapus job ${j.name}?`)) return;
                        const r = await act(() => api.syncDelete(j.name));
                        if (r) {
                          push('ok', 'Job dihapus');
                          load();
                        }
                      }}
                    >
                      <IconTrash size={13} />
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>

      <Card title="Riwayat eksekusi" className="" >
        <div className="card-body">
          {history.length === 0 ? (
            <Empty title="Belum ada riwayat" hint="Riwayat job sync muncul di sini setelah job dijalankan." />
          ) : (
            <table className="tbl">
              <thead>
                <tr>
                  <th>Waktu</th>
                  <th>Job</th>
                  <th className="num">Disalin</th>
                  <th className="num">Dihapus</th>
                  <th className="num">Dilewati</th>
                  <th>Hasil</th>
                </tr>
              </thead>
              <tbody>
                {history.map((h, i) => (
                  <tr key={i}>
                    <td className="muted">{when(h.ran_unix)}</td>
                    <td>{h.job}</td>
                    <td className="num">{h.copied}</td>
                    <td className="num">{h.deleted}</td>
                    <td className="num">{h.skipped}</td>
                    <td>
                      <Badge tone={h.ok ? 'ok' : 'err'}>{h.ok ? 'sukses' : 'gagal'}</Badge>{' '}
                      <span className="muted">{h.message}</span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </Card>

      {(creating || editing) && (
        <JobModal
          job={editing}
          onClose={() => {
            setCreating(false);
            setEditing(null);
          }}
          onDone={async () => {
            setCreating(false);
            setEditing(null);
            load();
          }}
        />
      )}
    </>
  );
}

function JobModal({
  job,
  onClose,
  onDone,
}: {
  job: SyncJob | null;
  onClose: () => void;
  onDone: () => void;
}) {
  const { push } = useToast();
  const [name, setName] = useState(job?.name ?? '');
  const [source, setSource] = useState(job?.source ?? '');
  const [dest, setDest] = useState(job?.dest ?? '');
  const [mode, setMode] = useState<SyncJob['mode']>(job?.mode ?? 'Mirror');
  const [conflict, setConflict] = useState<SyncJob['conflict']>(job?.conflict ?? 'NewestWins');
  const [cron, setCron] = useState(job?.schedule_cron ?? '');
  const [enabled, setEnabled] = useState(job?.enabled ?? true);

  return (
    <Modal
      title={job ? `Ubah job ${job.name}` : 'Job sync baru'}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose}>
            Batal
          </button>
          <button
            className="btn primary"
            onClick={async () => {
              try {
                await api.syncSave({
                  name: name.trim(),
                  source: source.trim(),
                  dest: dest.trim(),
                  mode,
                  conflict,
                  schedule_cron: cron.trim() || null,
                  enabled,
                } as Partial<SyncJob>);
                push('ok', 'Job disimpan');
                onDone();
              } catch (e) {
                push('err', e instanceof Error ? e.message : String(e));
              }
            }}
          >
            Simpan
          </button>
        </>
      }
    >
      <Field label="Nama job">
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder="Backup Foto" />
      </Field>
      <Field label="Sumber">
        <div style={{ display: 'flex', gap: 7 }}>
          <input type="text" value={source} onChange={(e) => setSource(e.target.value)} placeholder="C:\Users\Me\Foto" />
          <button
            className="btn"
            onClick={async () => {
              const picked = await pickFolder('Pilih folder sumber');
              if (picked) setSource(picked);
            }}
          >
            <IconPlus size={13} />
          </button>
        </div>
      </Field>
      <Field label="Tujuan">
        <div style={{ display: 'flex', gap: 7 }}>
          <input type="text" value={dest} onChange={(e) => setDest(e.target.value)} placeholder="D:\Backup\Foto" />
          <button
            className="btn"
            onClick={async () => {
              const picked = await pickFolder('Pilih folder tujuan');
              if (picked) setDest(picked);
            }}
          >
            <IconPlus size={13} />
          </button>
        </div>
      </Field>
      <div className="grid cols-2">
        <Field label="Mode">
          <select value={mode} onChange={(e) => setMode(e.target.value as SyncJob['mode'])}>
            {MODES.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Aturan konflik">
          <select value={conflict} onChange={(e) => setConflict(e.target.value as SyncJob['conflict'])}>
            {CONFLICTS.map((c) => (
              <option key={c} value={c}>
                {c}
              </option>
            ))}
          </select>
        </Field>
      </div>
      <Field label="Jadwal cron" hint="5 field: menit jam hari bulan hari-dalam-minggu. Contoh: 0 2 * * * (setiap hari 02:00).">
        <input type="text" value={cron} onChange={(e) => setCron(e.target.value)} placeholder="0 2 * * *" />
      </Field>
      <label className="check">
        <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
        Aktifkan job
      </label>
    </Modal>
  );
}
