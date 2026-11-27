import { useEffect, useState } from 'react';
import { api, bytes, MountRecord, Pool } from '../api';
import { Badge, Card, Empty, Field, Modal, Stat, useAction, useToast } from '../components/ui';
import { IconMount, IconPlus, IconRefresh } from '../components/icons';
import { pickFolder } from '../pick';

export default function Mounts() {
  const [mounts, setMounts] = useState<MountRecord[]>([]);
  const [free, setFree] = useState<string[]>([]);
  const [pools, setPools] = useState<Pool[]>([]);
  const [adding, setAdding] = useState(false);
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    try {
      const d = await api.driveList();
      setMounts(d.mounts);
      setFree(d.free_letters);
      setPools(await api.poolList());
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
          <h2>Mounts — drive virtual</h2>
          <p>
            Expose folder atau pool sebagai drive letter Windows (mis. O:, P:) memakai DefineDosDevice &amp;
            junction bawaan sistem — tanpa WinFsp, tanpa FUSE, tanpa instalasi aplikasi pihak ketiga.
          </p>
        </div>
        <div className="actions">
          <button className="btn" onClick={load}>
            <IconRefresh /> Segarkan
          </button>
          <button className="btn primary" onClick={() => setAdding(true)}>
            <IconPlus /> Mount baru
          </button>
        </div>
      </div>

      <div className="grid cols-3" style={{ marginBottom: 14 }}>
        <Stat label="Drive ter-mount" value={mounts.length} />
        <Stat label="Huruf bebas" value={free.length} hint={free.slice(0, 8).join(' ') + (free.length > 8 ? ' …' : '')} />
        <Stat label="Tampilan pool" value={mounts.filter((m) => m.kind === 'PoolView').length} tone="accent" />
      </div>

      <Card title="Drive aktif">
        {mounts.length === 0 ? (
          <Empty
            title="Belum ada drive virtual"
            hint="Buat drive untuk pool atau folder agar bisa diakses dari File Explorer, Office, atau game."
            icon={<IconMount size={26} />}
          />
        ) : (
          <table className="tbl">
            <thead>
              <tr>
                <th>Drive</th>
                <th>Label</th>
                <th>Target</th>
                <th>Jenis</th>
                <th>Dibuat</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {mounts.map((m) => (
                <tr key={m.id}>
                  <td>
                    <b>{m.letter}:</b>
                  </td>
                  <td>{m.label}</td>
                  <td className="path">{m.target}</td>
                  <td>
                    <Badge tone={m.kind === 'PoolView' ? 'info' : 'default'}>{m.kind}</Badge>
                  </td>
                  <td className="muted">{new Date(m.created_unix * 1000).toLocaleString()}</td>
                  <td style={{ textAlign: 'right' }}>
                    <button
                      className="btn sm danger"
                      onClick={async () => {
                        const r = await act(() => api.driveUnmount(m.letter));
                        if (r) {
                          push('ok', `Drive ${m.letter}: dilepas`);
                          load();
                        }
                      }}
                    >
                      Lepas
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>

      <Card title="Cara kerja" className="" >
        <div className="card-body">
          <ul style={{ margin: 0, paddingLeft: 18, color: 'var(--text-dim)', lineHeight: 1.7 }}>
            <li>
              <b>Folder</b> — dipetakan sebagai drive lewat DefineDosDevice (mekanisme yang sama dengan <code>subst</code>).
            </li>
            <li>
              <b>Tampilan pool</b> — folder gabungan dibuat dengan junction (mklink /J) sehingga isi dari semua disk
              dapat diakses lewat satu drive.
            </li>
            <li>
              <b>Cloud (rclone)</b> — bila rclone terpasang, remote cloud dapat di-mount sebagai drive lewat WinFsp;
              tanpa rclone, aplikasi tetap bekerja penuh untuk storage lokal.
            </li>
          </ul>
        </div>
      </Card>

      {adding && (
        <MountModal
          pools={pools}
          free={free}
          onClose={() => setAdding(false)}
          onDone={async () => {
            setAdding(false);
            load();
          }}
        />
      )}
    </>
  );
}

function MountModal({
  pools,
  free,
  onClose,
  onDone,
}: {
  pools: Pool[];
  free: string[];
  onClose: () => void;
  onDone: () => void;
}) {
  const { push } = useToast();
  const [mode, setMode] = useState<'folder' | 'pool' | 'member'>('folder');
  const [letter, setLetter] = useState(free[0] ?? 'O');
  const [path, setPath] = useState('');
  const [poolId, setPoolId] = useState(pools[0]?.id ?? '');
  const [diskId, setDiskId] = useState('');

  const pool = pools.find((p) => p.id === poolId);

  return (
    <Modal
      title="Mount drive virtual"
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
                if (mode === 'folder') {
                  if (!path.trim()) throw new Error('Pilih folder terlebih dahulu');
                  const rec = await api.driveMount(letter, path.trim());
                  push('ok', `Folder di-mount sebagai ${rec.letter}:`);
                } else if (mode === 'pool') {
                  const rec = await api.poolMountMerged(poolId, letter);
                  push('ok', `Pool di-mount sebagai ${rec.letter}:`);
                } else {
                  const rec = await api.driveMountMember(poolId, diskId, letter);
                  push('ok', `Disk di-mount sebagai ${rec.letter}:`);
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
      <Field label="Tipe">
        <div className="btn-group">
          <button className={mode === 'folder' ? 'on' : ''} onClick={() => setMode('folder')}>
            Folder
          </button>
          <button className={mode === 'pool' ? 'on' : ''} onClick={() => setMode('pool')}>
            Pool (gabungan)
          </button>
          <button className={mode === 'member' ? 'on' : ''} onClick={() => setMode('member')}>
            Disk pool
          </button>
        </div>
      </Field>

      <Field label="Drive letter">
        <select value={letter} onChange={(e) => setLetter(e.target.value)}>
          {free.map((l) => (
            <option key={l} value={l}>
              {l}:
            </option>
          ))}
        </select>
      </Field>

      {mode === 'folder' && (
        <Field label="Folder sumber">
          <div style={{ display: 'flex', gap: 7 }}>
            <input type="text" value={path} onChange={(e) => setPath(e.target.value)} placeholder="D:\Media" />
            <button
              className="btn"
              onClick={async () => {
                const picked = await pickFolder('Pilih folder');
                if (picked) setPath(picked);
              }}
            >
              <IconMount />
            </button>
          </div>
        </Field>
      )}

      {mode !== 'folder' && (
        <Field label="Pool">
          <select
            value={poolId}
            onChange={(e) => {
              setPoolId(e.target.value);
              setDiskId(pools.find((p) => p.id === e.target.value)?.disks[0]?.id ?? '');
            }}
          >
            {pools.length === 0 && <option value="">— belum ada pool —</option>}
            {pools.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name} ({p.disks.length} disk)
              </option>
            ))}
          </select>
        </Field>
      )}

      {mode === 'member' && pool && (
        <Field label="Disk">
          <select value={diskId} onChange={(e) => setDiskId(e.target.value)}>
            {pool.disks.map((d) => (
              <option key={d.id} value={d.id}>
                {d.label} — {bytes(d.total_bytes)}
              </option>
            ))}
          </select>
        </Field>
      )}
    </Modal>
  );
}
