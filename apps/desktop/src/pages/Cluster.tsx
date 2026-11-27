import { useEffect, useState } from 'react';
import { api, bytes, Cluster } from '../api';
import { Badge, Card, Empty, Field, Modal, Stat, useAction, useToast } from '../components/ui';
import { IconCluster, IconPlus, IconRefresh, IconTrash } from '../components/icons';
import { pickFolder } from '../pick';

export default function Cluster() {
  const [clusters, setClusters] = useState<Cluster[]>([]);
  const [adding, setAdding] = useState(false);
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    try {
      setClusters(await api.clusterList());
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
          <h2>Cluster — volume gabungan</h2>
          <p>
            Gabungkan beberapa folder lokal atau akun cloud menjadi satu volume logis dengan distribusi file
            otomatis dan redundansi antar member.
          </p>
        </div>
        <div className="actions">
          <button className="btn" onClick={load}>
            <IconRefresh /> Segarkan
          </button>
          <button className="btn primary" onClick={() => setAdding(true)}>
            <IconPlus /> Cluster baru
          </button>
        </div>
      </div>

      <div className="grid cols-3" style={{ marginBottom: 14 }}>
        <Stat label="Cluster" value={clusters.length} />
        <Stat
          label="Member"
          value={clusters.reduce((s, c) => s + c.members.length, 0)}
          tone="accent"
        />
        <Stat
          label="Kapasitas gabungan"
          value={bytes(clusters.reduce((s, c) => s + c.capacity_bytes, 0))}
          tone="green"
        />
      </div>

      {clusters.length === 0 ? (
        <Card>
          <Empty
            title="Belum ada cluster"
            hint="Cluster dipakai untuk menyatukan beberapa storage (disk, folder jaringan, akun cloud) menjadi satu volume dengan file tersebar otomatis."
            icon={<IconCluster size={28} />}
          />
        </Card>
      ) : (
        <div className="grid auto">
          {clusters.map((c) => (
            <ClusterCard key={c.id} cluster={c} onChanged={load} act={act} />
          ))}
        </div>
      )}

      {adding && (
        <ClusterModal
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

function ClusterCard({
  cluster,
  onChanged,
  act,
}: {
  cluster: Cluster;
  onChanged: () => void;
  act: <T,>(fn: () => Promise<T>, ok?: string) => Promise<T | null>;
}) {
  const { push } = useToast();
  const [label, setLabel] = useState('');
  const [target, setTarget] = useState('');
  const [kind, setKind] = useState<'Local' | 'Remote'>('Local');

  return (
    <Card
      title={cluster.name}
      subtitle={`Redundansi x${cluster.redundancy}`}
      actions={
        <>
          <button
            className="btn sm danger"
            onClick={async () => {
              if (!window.confirm(`Hapus cluster ${cluster.name}?`)) return;
              const r = await act(() => api.clusterDelete(cluster.id));
              if (r) {
                push('ok', 'Cluster dihapus');
                onChanged();
              }
            }}
          >
            <IconTrash />
          </button>
        </>
      }
    >
      <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
        {cluster.members.map((m) => (
          <div key={m.id} style={{ display: 'flex', alignItems: 'center', gap: 9 }}>
            <span className="dot ok" />
            <div style={{ flex: 1, minWidth: 0 }}>
              <div style={{ fontSize: 12.5 }}>{m.label}</div>
              <div className="path">{m.target}</div>
            </div>
            <Badge tone={m.kind === 'Remote' ? 'violet' : 'default'}>{m.kind}</Badge>
            <button
              className="btn sm"
              onClick={async () => {
                const r = await act(() => api.clusterRemoveMember(cluster.id, m.id));
                if (r) onChanged();
              }}
            >
              <IconTrash size={13} />
            </button>
          </div>
        ))}
        {cluster.members.length === 0 && <div className="card-sub">Belum ada member.</div>}
      </div>

      <div style={{ marginTop: 14, paddingTop: 12, borderTop: '1px solid var(--border-soft)' }}>
        <div style={{ display: 'flex', gap: 7, marginBottom: 8 }}>
          <input
            type="text"
            placeholder="Label member"
            value={label}
            onChange={(e) => setLabel(e.target.value)}
          />
          <select value={kind} onChange={(e) => setKind(e.target.value as 'Local' | 'Remote')} style={{ width: 110 }}>
            <option value="Local">Folder</option>
            <option value="Remote">Cloud</option>
          </select>
        </div>
        <div style={{ display: 'flex', gap: 7 }}>
          <input
            type="text"
            placeholder={kind === 'Local' ? 'D:\Backup' : 'nama remote rclone'}
            value={target}
            onChange={(e) => setTarget(e.target.value)}
          />
          {kind === 'Local' && (
            <button
              className="btn"
              onClick={async () => {
                const picked = await pickFolder('Pilih folder member');
                if (picked) setTarget(picked);
              }}
            >
              <IconPlus size={13} />
            </button>
          )}
          <button
            className="btn primary"
            onClick={async () => {
              if (!label.trim() || !target.trim()) {
                push('err', 'Label dan lokasi member wajib diisi');
                return;
              }
              const r = await act(() => api.clusterAddMember(cluster.id, label.trim(), target.trim(), kind));
              if (r) {
                setLabel('');
                setTarget('');
                onChanged();
              }
            }}
          >
            Tambah
          </button>
        </div>
      </div>
    </Card>
  );
}

function ClusterModal({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const { push } = useToast();
  const [name, setName] = useState('Cluster Utama');
  const [redundancy, setRedundancy] = useState(1);

  return (
    <Modal
      title="Cluster baru"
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
                await api.clusterCreate(name.trim() || 'Cluster', redundancy);
                onDone();
              } catch (e) {
                push('err', e instanceof Error ? e.message : String(e));
              }
            }}
          >
            Buat
          </button>
        </>
      }
    >
      <Field label="Nama cluster">
        <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <Field label="Redundansi" hint="Jumlah salinan per file antar member cluster.">
        <div className="btn-group">
          {[1, 2, 3].map((n) => (
            <button key={n} className={redundancy === n ? 'on' : ''} onClick={() => setRedundancy(n)}>
              x{n}
            </button>
          ))}
        </div>
      </Field>
    </Modal>
  );
}
