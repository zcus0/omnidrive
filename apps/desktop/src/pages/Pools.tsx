import { useEffect, useMemo, useState } from 'react';
import { api, bytes, FolderRule, PlacementRule, Pool, PoolFile, VerifyReport } from '../api';
import { Badge, Card, Empty, Field, Modal, Progress, Stat, useAction, useToast } from '../components/ui';
import { IconDisk, IconFile, IconFolder, IconPlus, IconRefresh, IconTrash, IconWarning, IconMount, IconShield } from '../components/icons';
import { pickFile, pickFolder } from '../pick';

type DiskDraft = { id: string; label: string; path: string };

export default function Pools() {
  const [pools, setPools] = useState<Pool[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    const list = await api.poolList();
    setPools(list);
    setSelected((cur) => (cur && list.some((p) => p.id === cur) ? cur : list[0]?.id ?? null));
    // re-check which disks are reachable (a disk may have been unplugged)
    for (const p of list) {
      api
        .poolRefreshHealth(p.id)
        .then((r) => {
          if (r.remounted) {
            push('ok', `Filesystem ${p.name} diperbarui — disk yang tidak terjangkau dilewati`);
          }
          setPools((cur) => cur.map((x) => (x.id === p.id ? r.pool : x)));
        })
        .catch(() => undefined);
    }
  };

  useEffect(() => {
    load().catch((e) => push('err', String(e)));
  }, []);

  const pool = useMemo(() => pools.find((p) => p.id === selected) ?? null, [pools, selected]);

  return (
    <>
      <div className="page-head">
        <div>
          <h2>Pools — DrivePool lokal</h2>
          <p>
            Gabungkan beberapa disk atau folder menjadi satu volume dengan duplikasi x1/x2/x3, aturan penempatan
            file, verifikasi integritas, perbaikan otomatis dan drive letter virtual.
          </p>
        </div>
        <div className="actions">
          <button className="btn" onClick={() => load().catch((e) => push('err', String(e)))}>
            <IconRefresh /> Segarkan
          </button>
          <button className="btn primary" onClick={() => setCreating(true)}>
            <IconPlus /> Pool baru
          </button>
        </div>
      </div>

      {pools.length === 0 ? (
        <Card>
          <Empty
            title="Belum ada pool"
            hint="Pool menggabungkan beberapa disk menjadi satu volume. File disimpan dengan jumlah salinan sesuai level duplikasi, dan file tetap file biasa di filesystem."
            icon={<IconDisk size={28} />}
          />
          <div style={{ display: 'flex', justifyContent: 'center' }}>
            <button className="btn primary" onClick={() => setCreating(true)}>
              <IconPlus /> Buat pool pertama
            </button>
          </div>
        </Card>
      ) : (
        <div className="split">
          <Card title="Pool tersedia" bodyClass="">
            <div style={{ padding: 8 }}>
              {pools.map((p) => (
                <div
                  key={p.id}
                  className={`list-item ${p.id === selected ? 'on' : ''}`}
                  onClick={() => setSelected(p.id)}
                >
                  <div style={{ flex: 1, minWidth: 0 }}>
                    <div className="name">{p.name}</div>
                    <div className="sub">
                      {p.stats.total_disks} disk · x{p.duplication} · {bytes(p.stats.stored_bytes)}
                    </div>
                  </div>
                  {p.stats.degraded_files > 0 ? (
                    <Badge tone="warn">{p.stats.degraded_files}</Badge>
                  ) : (
                    <Badge tone="ok">aman</Badge>
                  )}
                </div>
              ))}
            </div>
          </Card>

          {pool && (
            <PoolDetail
              key={pool.id}
              pool={pool}
              onChanged={async () => {
                await load();
              }}
              act={act}
            />
          )}
        </div>
      )}

      {creating && (
        <CreatePoolModal
          onClose={() => setCreating(false)}
          onCreated={async (id) => {
            setCreating(false);
            await load();
            setSelected(id);
            push('ok', 'Pool dibuat. Tambahkan folder disk lalu mulai menyalin file.');
          }}
        />
      )}
    </>
  );
}

function PoolDetail({
  pool,
  onChanged,
  act,
}: {
  pool: Pool;
  onChanged: () => Promise<void>;
  act: <T,>(fn: () => Promise<T>, ok?: string) => Promise<T | null>;
}) {
  const { push } = useToast();
  const [tab, setTab] = useState<'disks' | 'files' | 'rules' | 'folders' | 'health'>('disks');
  const [files, setFiles] = useState<PoolFile[]>([]);
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [mountOpen, setMountOpen] = useState(false);
  const [addDiskOpen, setAddDiskOpen] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const s = pool.stats;
  const pct = s.capacity_bytes > 0 ? (s.stored_bytes / s.capacity_bytes) * 100 : 0;

  const reloadFiles = async () => {
    try {
      setFiles(await api.poolFiles(pool.id, ''));
    } catch (e) {
      push('err', String(e));
    }
  };

  useEffect(() => {
    reloadFiles();
  }, [pool.id, pool.stats.file_count]);

  return (
    <>
      <div className="card" style={{ marginBottom: 14 }}>
        <div className="card-head">
          <div>
            <h3>
              {pool.name} <Badge tone="info">x{pool.duplication} duplikasi</Badge>
            </h3>
            <div className="card-sub">
              {s.total_disks} disk · {s.healthy_disks} sehat · {s.file_count} file
            </div>
          </div>
          <div className="actions">
            <div className="btn-group" title="Jumlah salinan per file">
              {[1, 2, 3].map((n) => (
                <button
                  key={n}
                  className={pool.duplication === n ? 'on' : ''}
                  onClick={async () => {
                    const r = await act(() => api.poolSetDuplication(pool.id, n));
                    if (r) {
                      push('ok', `Duplikasi diubah ke x${n}. Klik "Perbaiki" untuk membuat salinan yang kurang.`);
                      onChanged();
                    }
                  }}
                >
                  x{n}
                </button>
              ))}
            </div>
            <button
              className="btn"
              onClick={async () => {
                const r = await act(() => api.poolVerify(pool.id));
                if (r) {
                  setReport(r as VerifyReport);
                  setTab('health');
                  push('ok', 'Verifikasi selesai');
                }
              }}
            >
              <IconFile /> Verifikasi
            </button>
            <button
              className="btn"
              onClick={async () => {
                const r = await act(() => api.poolRepair(pool.id));
                if (r) {
                  push('ok', `${(r as any).repaired} salinan dibuat ulang`);
                  onChanged();
                  reloadFiles();
                }
              }}
            >
              Perbaiki
            </button>
            <button
              className="btn"
              onClick={async () => {
                const r = await act(() => api.poolRebalance(pool.id));
                if (r) {
                  push('ok', `${(r as any).moved} file dipindahkan untuk penyeimbangan`);
                  onChanged();
                  reloadFiles();
                }
              }}
            >
              Seimbangkan
            </button>
            <button className="btn" onClick={() => setMountOpen(true)}>
              <IconMount /> Mount drive
            </button>
            <button className="btn" onClick={() => setImportOpen(true)}>
              <IconPlus /> Masukkan file
            </button>
          </div>
        </div>
        <div className="card-body">
          <div className="grid cols-4">
            <Stat label="Kapasitas" value={bytes(s.capacity_bytes)} hint={`${pct.toFixed(1)}% terpakai`} />
            <Stat label="Data unik" value={bytes(s.unique_bytes)} hint={`${bytes(s.stored_bytes)} tersimpan`} tone="accent" />
            <Stat label="Bebas" value={bytes(s.free_bytes)} tone="green" />
            <Stat
              label="Integritas"
              value={s.degraded_files === 0 ? 'Sehat' : `${s.degraded_files} kurang`}
              tone={s.degraded_files === 0 ? 'green' : 'amber'}
              hint={`${report ? `Dicek: ${report.checked}` : 'Belum diverifikasi'}`}
            />
          </div>
          <div style={{ marginTop: 14 }}>
            <Progress percent={pct} />
          </div>
        </div>
      </div>

      <div className="tabs">
        <button className={`tab ${tab === 'disks' ? 'on' : ''}`} onClick={() => setTab('disks')}>
          Disk ({pool.disks.length})
        </button>
        <button className={`tab ${tab === 'files' ? 'on' : ''}`} onClick={() => setTab('files')}>
          File ({files.length})
        </button>
        <button className={`tab ${tab === 'rules' ? 'on' : ''}`} onClick={() => setTab('rules')}>
          Aturan penempatan ({pool.rules.length})
        </button>
        <button className={`tab ${tab === 'folders' ? 'on' : ''}`} onClick={() => setTab('folders')}>
          Duplikasi per folder ({pool.folder_rules?.length ?? 0})
        </button>
        <button className={`tab ${tab === 'health' ? 'on' : ''}`} onClick={() => setTab('health')}>
          Kesehatan
        </button>
      </div>

      {tab === 'disks' && (
        <Card
          title="Disk anggota"
          subtitle="Kuota = batas persen kapasitas disk yang boleh dipakai pool (0 = tanpa batas). Melepas disk akan memindahkan file-nya ke disk lain."
          actions={
            <>
              <button
                className="btn sm"
                onClick={async () => {
                  const r = await act(() => api.poolEnforceQuotas(pool.id));
                  if (r) {
                    push('ok', `${(r as any).moved} file dipindahkan agar kuota terpenuhi`);
                    onChanged();
                  }
                }}
              >
                Terapkan kuota
              </button>
              <button className="btn sm" onClick={() => setAddDiskOpen(true)}>
                <IconPlus /> Tambah disk
              </button>
            </>
          }
        >
          {pool.disks.length === 0 ? (
            <Empty title="Belum ada disk" hint="Tambahkan folder disk untuk mulai menyimpan file." />
          ) : (
            <table className="tbl">
              <thead>
                <tr>
                  <th>Disk</th>
                  <th>Lokasi</th>
                  <th style={{ width: 190 }}>Penggunaan</th>
                  <th className="num">Bebas</th>
                  <th className="num">Data pool</th>
                  <th style={{ width: 110 }}>Kuota</th>
                  <th>Status</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {pool.disks.map((d) => (
                  <tr key={d.id}>
                    <td>
                      <b>{d.label}</b>
                      <div className="muted mono">{d.id}</div>
                    </td>
                    <td className="path">{d.path}</td>
                    <td>
                      <div className="usage-line">
                        <Progress percent={d.used_pct} />
                        <span style={{ width: 44, textAlign: 'right' }}>{d.used_pct.toFixed(0)}%</span>
                      </div>
                    </td>
                    <td className="num">{bytes(d.free_bytes)}</td>
                    <td className="num">{bytes(d.pool_bytes)}</td>
                    <td>
                      <div style={{ display: 'flex', gap: 4, alignItems: 'center' }}>
                        <input
                          type="number"
                          min={0}
                          max={100}
                          style={{ width: 58 }}
                          defaultValue={d.quota_pct}
                          title="Persen kapasitas disk yang boleh dipakai pool"
                          onBlur={async (e) => {
                            const pct = Math.max(0, Math.min(100, Number(e.target.value) || 0));
                            const r = await act(() => api.poolSetQuota(pool.id, d.id, pct, d.quota_bytes));
                            if (r) {
                              push('ok', `Kuota ${d.label} = ${pct}%`);
                              onChanged();
                            }
                          }}
                        />
                        <span className="muted" style={{ fontSize: 11 }}>
                          %
                        </span>
                      </div>
                    </td>
                    <td>
                      {d.damaged ? (
                        <Badge tone="err">rusak</Badge>
                      ) : d.offline ? (
                        <Badge tone="err">offline</Badge>
                      ) : d.over_quota ? (
                        <Badge tone="warn">di atas kuota</Badge>
                      ) : d.read_only ? (
                        <Badge tone="warn">read-only</Badge>
                      ) : (
                        <Badge tone="ok">sehat</Badge>
                      )}
                    </td>
                    <td style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>
                      <button
                        className="btn sm"
                        title="Pindahkan file disk ini ke disk lain"
                        onClick={async () => {
                          const r = await act(() => api.poolMigrateDisk(pool.id, d.id));
                          if (r) {
                            push('ok', `${(r as any).moved} file dipindahkan ke disk lain`);
                            onChanged();
                          }
                        }}
                      >
                        Pindahkan
                      </button>{' '}
                      <button
                        className="btn sm"
                        onClick={async () => {
                          const letter = window.prompt('Mount disk ini sebagai drive letter (mis. O):');
                          if (!letter) return;
                          const r = await act(() => api.driveMountMember(pool.id, d.id, letter));
                          if (r) push('ok', `Disk ${d.label} di-mount sebagai ${letter.toUpperCase()}:`);
                        }}
                      >
                        Mount
                      </button>{' '}
                      <button
                        className="btn sm danger"
                        onClick={async () => {
                          if (
                            !window.confirm(
                              `Lepas disk ${d.label} dari pool? File di disk ini dipindahkan ke disk lain — data pool tidak hilang.`,
                            )
                          )
                            return;
                          const r = await act(() => api.poolRemoveDisk(pool.id, d.id, true));
                          if (r) {
                            push(
                              'ok',
                              `Disk dilepas${(r as any).moved ? `, ${(r as any).moved} file dipindahkan` : ''}`,
                            );
                            onChanged();
                          }
                        }}
                      >
                        <IconTrash />
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Card>
      )}

      {tab === 'files' && (
        <Card
          title="File dalam pool"
          subtitle="Salinan per file ditampilkan sebagai chip; warna merah berarti jumlah salinan kurang dari level duplikasi."
          actions={
            <button className="btn sm" onClick={reloadFiles}>
              <IconRefresh />
            </button>
          }
        >
          {files.length === 0 ? (
            <Empty title="Pool masih kosong" hint="Masukkan file dengan tombol “Masukkan file” atau salin dari Explorer." />
          ) : (
            <table className="tbl">
              <thead>
                <tr>
                  <th>Nama</th>
                  <th className="num">Ukuran</th>
                  <th className="num">Salinan</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {files.slice(0, 500).map((f) => (
                  <tr key={f.path}>
                    <td className="path">{f.path}</td>
                    <td className="num">{bytes(f.size)}</td>
                    <td className="num">
                      <span style={{ display: 'inline-flex', gap: 3 }}>
                        {f.copies.map((c) => (
                          <span key={c} className={`copy-chip ${f.degraded ? 'miss' : ''}`}>
                            {c}
                          </span>
                        ))}
                      </span>
                    </td>
                    <td style={{ textAlign: 'right' }}>
                      <button
                        className="btn sm danger"
                        onClick={async () => {
                          if (!window.confirm(`Hapus ${f.path} dari pool?`)) return;
                          const r = await act(() => api.poolDeleteFile(pool.id, f.path));
                          if (r) {
                            push('ok', 'File dihapus');
                            onChanged();
                            reloadFiles();
                          }
                        }}
                      >
                        <IconTrash />
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Card>
      )}

      {tab === 'rules' && (
        <RulesEditor
          pool={pool}
          onChanged={onChanged}
          act={act}
        />
      )}

      {tab === 'folders' && (
        <FolderRulesEditor pool={pool} onChanged={onChanged} act={act} />
      )}

      {tab === 'health' && (
        <Card title="Kesehatan & verifikasi">
          {report ? (
            <>
              <div className="grid cols-4" style={{ marginBottom: 14 }}>
                <Stat label="File diperiksa" value={report.checked} />
                <Stat label="Sehat" value={report.healthy} tone="green" />
                <Stat label="Kurang salinan" value={report.missing_copies} tone="amber" />
                <Stat label="Ukuran tidak cocok" value={report.size_mismatch} tone="red" />
              </div>
              {report.degraded.length > 0 && (
                <>
                  <h4>Kurang salinan</h4>
                  <div className="path" style={{ marginBottom: 10 }}>
                    {report.degraded.slice(0, 40).join(', ')}
                  </div>
                </>
              )}
              <button
                className="btn"
                onClick={async () => {
                  const r = await act(() => api.poolRepair(pool.id));
                  if (r) {
                    push('ok', `${(r as any).repaired} salinan diperbaiki`);
                    onChanged();
                  }
                }}
              >
                Perbaiki salinan yang kurang
              </button>
            </>
          ) : (
            <Empty
              title="Belum ada laporan"
              hint="Jalankan verifikasi untuk memeriksa jumlah salinan dan konsistensi ukuran file di setiap disk."
              icon={<IconWarning size={24} />}
            />
          )}
        </Card>
      )}

      {mountOpen && (
        <MountPoolModal pool={pool} onClose={() => setMountOpen(false)} onDone={async () => { setMountOpen(false); onChanged(); }} />
      )}
      {addDiskOpen && (
        <AddDiskModal
          pool={pool}
          onClose={() => setAddDiskOpen(false)}
          onDone={async () => {
            setAddDiskOpen(false);
            onChanged();
          }}
        />
      )}
      {importOpen && (
        <ImportModal
          pool={pool}
          onClose={() => setImportOpen(false)}
          onDone={async () => {
            setImportOpen(false);
            onChanged();
            reloadFiles();
          }}
        />
      )}
    </>
  );
}

function RulesEditor({
  pool,
  onChanged,
  act,
}: {
  pool: Pool;
  onChanged: () => Promise<void>;
  act: <T,>(fn: () => Promise<T>, ok?: string) => Promise<T | null>;
}) {
  const { push } = useToast();
  const [rules, setRules] = useState<PlacementRule[]>(pool.rules);

  useEffect(() => setRules(pool.rules), [pool.rules]);

  const update = async (next: PlacementRule[]) => {
    const r = await act(() => api.poolSetRules(pool.id, next));
    if (r) {
      setRules(next);
      push('ok', 'Aturan penempatan disimpan');
      onChanged();
    }
  };

  return (
    <Card
      title="Aturan penempatan file"
      subtitle="Contoh: *.iso → disk d1 (film), *.mp4 → disk d2 (video), budget* → disk d3."
      actions={
        <button className="btn sm primary" onClick={() => update([...rules, { pattern: '*.ext', disk_ids: [], min_size: 0, max_size: 0 }])}>
          <IconPlus /> Tambah aturan
        </button>
      }
    >
      {rules.length === 0 ? (
        <Empty title="Belum ada aturan" hint="Tanpa aturan, file distributes ke disk dengan ruang kosong terbesar." />
      ) : (
        <table className="tbl">
          <thead>
            <tr>
              <th>Pola</th>
              <th>Disk tujuan</th>
              <th className="num">Min size</th>
              <th className="num">Max size</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {rules.map((r, i) => (
              <tr key={i}>
                <td>
                  <input
                    type="text"
                    value={r.pattern}
                    onChange={(e) => {
                      const next = [...rules];
                      next[i] = { ...r, pattern: e.target.value };
                      setRules(next);
                    }}
                    onBlur={() => update(rules)}
                  />
                </td>
                <td>
                  <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                    {pool.disks.map((d) => {
                      const on = r.disk_ids.includes(d.id);
                      return (
                        <button
                          key={d.id}
                          className={`btn sm ${on ? 'primary' : ''}`}
                          onClick={() => {
                            const next = [...rules];
                            next[i] = {
                              ...r,
                              disk_ids: on ? r.disk_ids.filter((x) => x !== d.id) : [...r.disk_ids, d.id],
                            };
                            update(next);
                          }}
                        >
                          {d.label}
                        </button>
                      );
                    })}
                    {r.disk_ids.length === 0 && <span className="muted">semua disk</span>}
                  </div>
                </td>
                <td className="num" style={{ width: 110 }}>
                  <input
                    type="number"
                    value={r.min_size}
                    onChange={(e) => {
                      const next = [...rules];
                      next[i] = { ...r, min_size: Number(e.target.value) };
                      setRules(next);
                    }}
                    onBlur={() => update(rules)}
                  />
                </td>
                <td className="num" style={{ width: 110 }}>
                  <input
                    type="number"
                    value={r.max_size}
                    onChange={(e) => {
                      const next = [...rules];
                      next[i] = { ...r, max_size: Number(e.target.value) };
                      setRules(next);
                    }}
                    onBlur={() => update(rules)}
                  />
                </td>
                <td style={{ textAlign: 'right' }}>
                  <button className="btn sm danger" onClick={() => update(rules.filter((_, x) => x !== i))}>
                    <IconTrash />
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  );
}

function FolderRulesEditor({
  pool,
  onChanged,
  act,
}: {
  pool: Pool;
  onChanged: () => Promise<void>;
  act: <T,>(fn: () => Promise<T>, ok?: string) => Promise<T | null>;
}) {
  const { push } = useToast();
  const [rules, setRules] = useState<FolderRule[]>(pool.folder_rules ?? []);

  useEffect(() => setRules(pool.folder_rules ?? []), [pool.folder_rules]);

  const update = async (next: FolderRule[]) => {
    const r = await act(() => api.poolSetFolderRules(pool.id, next));
    if (r) {
      setRules(next);
      push('ok', 'Aturan duplikasi per folder disimpan');
      onChanged();
    }
  };

  return (
    <Card
      title="Duplikasi per folder"
      subtitle="Folder paling spesifik menang. Contoh: Movies → x3, Movies/4K → x2, default pool x1."
      actions={
        <button
          className="btn sm primary"
          onClick={() => update([...rules, { prefix: '', duplication: 2 }])}
        >
          <IconPlus /> Tambah folder
        </button>
      }
    >
      {rules.length === 0 ? (
        <Empty
          title="Semua folder mengikuti duplikasi pool"
          hint="Tambahkan folder untuk kecuali tingkat duplikasi, misalnya folder film x3 sementara folder foto tetap x1."
        />
      ) : (
        <table className="tbl">
          <thead>
            <tr>
              <th>Folder di dalam pool</th>
              <th style={{ width: 220 }}>Duplikasi</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {rules.map((r, i) => (
              <tr key={i}>
                <td>
                  <input
                    type="text"
                    value={r.prefix}
                    placeholder="Movies"
                    onChange={(e) => {
                      const next = [...rules];
                      next[i] = { ...r, prefix: e.target.value };
                      setRules(next);
                    }}
                    onBlur={() => update(rules)}
                  />
                </td>
                <td>
                  <div className="btn-group">
                    {[1, 2, 3].map((n) => (
                      <button
                        key={n}
                        className={r.duplication === n ? 'on' : ''}
                        onClick={() => {
                          const next = [...rules];
                          next[i] = { ...r, duplication: n };
                          update(next);
                        }}
                      >
                        x{n}
                      </button>
                    ))}
                  </div>
                </td>
                <td style={{ textAlign: 'right' }}>
                  <button className="btn sm danger" onClick={() => update(rules.filter((_, x) => x !== i))}>
                    <IconTrash />
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  );
}

function MergedNote() {
  const [installed, setInstalled] = useState<boolean | null>(null);
  const { push } = useToast();

  useEffect(() => {
    api
      .winfspStatus()
      .then((s) => setInstalled(s.installed))
      .catch(() => setInstalled(null));
  }, []);

  if (installed === null) return null;
  if (installed) {
    return (
      <div className="alert info" style={{ marginBottom: 12 }}>
        <IconShield size={15} />
        <div>
          WinFsp terpasang — filesystem nyata siap dipakai. Drive menampilkan gabungan semua file dari semua
          disk; file yang ditulis masuk ke disk utama lalu disalin ke disk lain oleh mesin duplikasi.
        </div>
      </div>
    );
  }
  return (
    <div className="alert warn" style={{ marginBottom: 12 }}>
      <IconWarning size={15} />
      <div style={{ flex: 1 }}>
        <b>WinFsp belum terpasang.</b> Ini driver kernel sekali pasang untuk bisa membuat drive gabungan
        sungguhan (butuh 1 persetujuan admin, sekali saja).
        <button
          className="btn sm"
          style={{ marginLeft: 10 }}
          onClick={async () => {
            try {
              const r = await api.winfspInstall();
              setInstalled(r.installed);
              push(r.installed ? 'ok' : 'err', r.installed ? 'WinFsp terpasang' : 'Instalasi dibatalkan');
            } catch (e) {
              push('err', e instanceof Error ? e.message : String(e));
            }
          }}
        >
          Pasang WinFsp
        </button>
      </div>
    </div>
  );
}

function CreatePoolModal({ onClose, onCreated }: { onClose: () => void; onCreated: (id: string) => void }) {
  const { push } = useToast();
  const [name, setName] = useState('Pool Utama');
  const [dup, setDup] = useState(1);
  const [disks, setDisks] = useState<DiskDraft[]>([{ id: 'd1', label: 'Disk 1', path: '' }]);
  const [saving, setSaving] = useState(false);

  const addRow = () =>
    setDisks([...disks, { id: `d${disks.length + 1}`, label: `Disk ${disks.length + 1}`, path: '' }]);

  const save = async () => {
    const valid = disks.filter((d) => d.path.trim());
    if (!name.trim() || valid.length === 0) {
      push('err', 'Nama pool dan minimal satu folder disk wajib diisi');
      return;
    }
    setSaving(true);
    try {
      const pool = await api.poolCreate(name.trim(), valid, dup);
      onCreated(pool.id);
    } catch (e) {
      push('err', e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      title="Pool baru"
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose}>
            Batal
          </button>
          <button className="btn primary" onClick={save} disabled={saving}>
            Buat pool
          </button>
        </>
      }
    >
      <Field label="Nama pool">
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <Field label="Duplikasi" hint="Jumlah salinan per file. x2 berarti aman bila satu disk gagal.">
        <div className="btn-group">
          {[1, 2, 3].map((n) => (
            <button key={n} className={dup === n ? 'on' : ''} onClick={() => setDup(n)}>
              x{n}
            </button>
          ))}
        </div>
      </Field>
      <Field label="Folder disk">
        <div style={{ display: 'flex', flexDirection: 'column', gap: 9 }}>
          {disks.map((d, i) => (
            <div key={i} style={{ display: 'flex', gap: 7, alignItems: 'center' }}>
              <input
                type="text"
                value={d.label}
                style={{ width: 120 }}
                onChange={(e) => {
                  const next = [...disks];
                  next[i] = { ...d, label: e.target.value };
                  setDisks(next);
                }}
              />
              <input
                type="text"
                placeholder="Folder disk, mis. D:\Media"
                value={d.path}
                onChange={(e) => {
                  const next = [...disks];
                  next[i] = { ...d, path: e.target.value };
                  setDisks(next);
                }}
              />
              <button
                className="btn"
                title="Pilih folder"
                onClick={async () => {
                  const picked = await pickFolder('Pilih folder disk');
                  if (picked) {
                    const next = [...disks];
                    next[i] = { ...d, path: picked };
                    setDisks(next);
                  }
                }}
              >
                <IconFolder />
              </button>
              <button
                className="btn danger"
                onClick={() => setDisks(disks.filter((_, x) => x !== i))}
                disabled={disks.length === 1}
              >
                <IconTrash />
              </button>
            </div>
          ))}
          <button className="btn sm" onClick={addRow}>
            <IconPlus /> Tambah disk lain
          </button>
        </div>
      </Field>
    </Modal>
  );
}

function AddDiskModal({ pool, onClose, onDone }: { pool: Pool; onClose: () => void; onDone: () => void }) {
  const { push } = useToast();
  const [label, setLabel] = useState(`Disk ${pool.disks.length + 1}`);
  const [path, setPath] = useState('');
  const [id, setId] = useState(`d${pool.disks.length + 1}`);

  return (
    <Modal
      title="Tambah disk ke pool"
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose}>
            Batal
          </button>
          <button
            className="btn primary"
            onClick={async () => {
              if (!path.trim()) {
                push('err', 'Pilih folder disk terlebih dahulu');
                return;
              }
              try {
                await api.poolAddDisk(pool.id, id, label, path);
                push('ok', 'Disk ditambahkan. Jalankan "Seimbangkan" untuk menyalin file ke disk baru.');
                onDone();
              } catch (e) {
                push('err', e instanceof Error ? e.message : String(e));
              }
            }}
          >
            Tambahkan
          </button>
        </>
      }
    >
      <Field label="ID disk">
        <input type="text" value={id} onChange={(e) => setId(e.target.value)} />
      </Field>
      <Field label="Label">
        <input type="text" value={label} onChange={(e) => setLabel(e.target.value)} />
      </Field>
      <Field label="Folder">
        <div style={{ display: 'flex', gap: 7 }}>
          <input type="text" value={path} onChange={(e) => setPath(e.target.value)} placeholder="D:\Media" />
          <button
            className="btn"
            onClick={async () => {
              const picked = await pickFolder('Pilih folder disk');
              if (picked) setPath(picked);
            }}
          >
            <IconFolder />
          </button>
        </div>
      </Field>
    </Modal>
  );
}

function ImportModal({ pool, onClose, onDone }: { pool: Pool; onClose: () => void; onDone: () => void }) {
  const { push } = useToast();
  const [src, setSrc] = useState('');
  const [rel, setRel] = useState('');

  return (
    <Modal
      title="Masukkan file ke pool"
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose}>
            Batal
          </button>
          <button
            className="btn primary"
            onClick={async () => {
              if (!src.trim()) {
                push('err', 'Pilih file sumber terlebih dahulu');
                return;
              }
              try {
                const r = await api.poolImport(pool.id, src, rel.trim() || undefined);
                push('ok', `${r.path} disimpan di ${r.copies.join(', ')}`);
                onDone();
              } catch (e) {
                push('err', e instanceof Error ? e.message : String(e));
              }
            }}
          >
            Masukkan
          </button>
        </>
      }
    >
      <Field label="File sumber">
        <div style={{ display: 'flex', gap: 7 }}>
          <input type="text" value={src} onChange={(e) => setSrc(e.target.value)} placeholder="C:\Videos\clip.mp4" />
          <button
            className="btn"
            onClick={async () => {
              const picked = await pickFile('Pilih file');
              if (picked) setSrc(picked);
            }}
          >
            <IconFile />
          </button>
        </div>
      </Field>
      <Field label="Lokasi di dalam pool (opsional)" hint="Kosongkan untuk memakai nama file asli.">
        <input type="text" value={rel} onChange={(e) => setRel(e.target.value)} placeholder="Videos/clip.mp4" />
      </Field>
    </Modal>
  );
}

function MountPoolModal({ pool, onClose, onDone }: { pool: Pool; onClose: () => void; onDone: () => void }) {
  const { push } = useToast();
  const [letters, setLetters] = useState<string[]>([]);
  const [letter, setLetter] = useState('O');
  const [mode, setMode] = useState<'member' | 'merged'>('merged');
  const [diskId, setDiskId] = useState(pool.disks[0]?.id ?? '');

  useEffect(() => {
    api
      .driveList()
      .then((d) => {
        setLetters(d.free_letters);
        setLetter((cur) => (d.free_letters.includes(cur) ? cur : d.free_letters[0] ?? 'O'));
      })
      .catch(() => setLetters([]));
  }, []);

  return (
    <Modal
      title="Mount pool sebagai drive"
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
                if (mode === 'merged') {
                  const rec = await api.poolMountMerged(pool.id, letter);
                  push('ok', `Filesystem gabungan aktif di ${rec.letter}: — semua file dari semua disk`);
                } else {
                  const rec = await api.driveMountMember(pool.id, diskId, letter);
                  push('ok', `Disk ter-mount sebagai ${rec.letter}:`);
                }
                onDone();
              } catch (e) {
                push('err', e instanceof Error ? e.message : String(e));
              }
            }}
          >
            Mount
          </button>
        </>
      }
    >
      <Field label="Drive letter">
        <select value={letter} onChange={(e) => setLetter(e.target.value)}>
          {letters.map((l) => (
            <option key={l} value={l}>
              {l}:
            </option>
          ))}
        </select>
      </Field>
      <Field label="Mode">
        <div className="btn-group">
          <button className={mode === 'merged' ? 'on' : ''} onClick={() => setMode('merged')}>
            Filesystem gabungan
          </button>
          <button className={mode === 'member' ? 'on' : ''} onClick={() => setMode('member')}>
            Satu disk
          </button>
        </div>
      </Field>
      {mode === 'member' && (
        <Field label="Disk">
          <select value={diskId} onChange={(e) => setDiskId(e.target.value)}>
            {pool.disks.map((d) => (
              <option key={d.id} value={d.id}>
                {d.label} — {d.path}
              </option>
            ))}
          </select>
        </Field>
      )}
      {mode === 'merged' && <MergedNote />}
      <p className="card-sub">
        {mode === 'merged' ? (
          <>
            Filesystem gabungan: satu drive letter berisi semua file dari semua disk. Disajikan lewat rclone
            union + WebDAV (Windows_client WebDAV membatasi file 50&nbsp;MB). File yang ditulis masuk ke pool lalu
            disalin ke disk lain sesuai level duplikasi.
          </>
        ) : (
          <>Satu disk anggota pool di-mount sebagai drive letter biasa.</>
        )}
      </p>
    </Modal>
  );
}
