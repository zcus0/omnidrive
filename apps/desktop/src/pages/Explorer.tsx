import { useCallback, useEffect, useMemo, useState } from 'react';
import { api, bytes, Entry, Source, when } from '../api';
import { Badge, Card, Empty, useAction, useToast } from '../components/ui';
import { IconArrowRight, IconChevron, IconFile, IconFolder, IconPlus, IconRefresh, IconTrash } from '../components/icons';
import { pickFolder } from '../pick';

type PaneState = {
  sourceId: string;
  path: string;
  entries: Entry[];
  selected: string | null;
};

const EMPTY: PaneState = { sourceId: '', path: '', entries: [], selected: null };

export default function Explorer() {
  const [sources, setSources] = useState<Source[]>([]);
  const [left, setLeft] = useState<PaneState>(EMPTY);
  const [right, setRight] = useState<PaneState>(EMPTY);
  const [filter, setFilter] = useState('');
  const { push } = useToast();
  const act = useAction();

  const loadSources = useCallback(async () => {
    try {
      const list = await api.sourceList();
      setSources(list);
      setLeft((p) => (p.sourceId ? p : { ...p, sourceId: list[0]?.id ?? '' }));
      setRight((p) => (p.sourceId ? p : { ...p, sourceId: list[1]?.id ?? list[0]?.id ?? '' }));
    } catch (e) {
      push('err', e instanceof Error ? e.message : String(e));
    }
  }, [push]);

  const listDir = useCallback(
    async (pane: PaneState): Promise<PaneState> => {
      if (!pane.sourceId) return { ...pane, entries: [] };
      try {
        const entries = await api.explorerList(pane.sourceId, pane.path);
        return { ...pane, entries, selected: null };
      } catch (e) {
        push('err', e instanceof Error ? e.message : String(e));
        return { ...pane, entries: [] };
      }
    },
    [push],
  );

  useEffect(() => {
    loadSources();
  }, [loadSources]);

  useEffect(() => {
    if (left.sourceId) listDir(left).then(setLeft);
  }, [left.sourceId, left.path]);
  useEffect(() => {
    if (right.sourceId) listDir(right).then(setRight);
  }, [right.sourceId, right.path]);

  const refresh = () => {
    listDir(left).then(setLeft);
    listDir(right).then(setRight);
  };

  const transfer = async (moveFiles: boolean) => {
    const sel = left.selected;
    const dst = right.selected ?? right.path;
    if (!sel || !right.sourceId) {
      push('err', 'Pilih file di panel kiri dan pastikan panel kanan punya sumber');
      return;
    }
    const r = await act(() => api.explorerCopy(left.sourceId, sel, right.sourceId, dst, moveFiles));
    if (r) {
      push('ok', `${(r as any).files} file ${moveFiles ? 'dipindahkan' : 'disalin'} (${bytes((r as any).bytes)})`);
      refresh();
    }
  };

  const visible = (pane: PaneState) =>
    pane.entries.filter((e) => (filter ? e.name.toLowerCase().includes(filter.toLowerCase()) : true));

  const totalSize = (pane: PaneState) => pane.entries.reduce((s, e) => s + (e.is_dir ? 0 : e.size), 0);

  return (
    <>
      <div className="page-head">
        <div>
          <h2>Explorer — dual pane</h2>
          <p>
            Panel kiri = sumber, panel kanan = tujuan. Transfer antar folder lokal, pool, dan cloud remote
            berjalan langsung di dalam aplikasi.
          </p>
        </div>
        <div className="actions">
          <button className="btn" onClick={refresh}>
            <IconRefresh /> Segarkan
          </button>
          <button
            className="btn"
            onClick={async () => {
              const r = await act(() => api.sourceDiscover());
              if (r) {
                push('ok', `${(r as any).discovered} sumber ditemukan`);
                loadSources();
              }
            }}
          >
            Deteksi drive &amp; cloud
          </button>
          <button
            className="btn primary"
            onClick={async () => {
              const folder = await pickFolder('Tambah folder sebagai sumber');
              if (!folder) {
                const manual = window.prompt('Path folder sumber:');
                if (!manual) return;
                await act(() => api.sourceAdd('Folder', manual));
              } else {
                await act(() => api.sourceAdd(folder.split(/[\\/]/).filter(Boolean).pop() ?? 'Folder', folder));
              }
              loadSources();
            }}
          >
            <IconPlus /> Tambah folder
          </button>
        </div>
      </div>

      <div className="panes">
        <Pane
          title="Sumber"
          state={left}
          sources={sources}
          onSource={(id) => setLeft({ ...left, sourceId: id, path: '' })}
          onOpen={(path) => setLeft((p) => ({ ...p, path }))}
          onSelect={(path) => setLeft((p) => ({ ...p, selected: path }))}
          onRefresh={() => listDir(left).then(setLeft)}
          onMkdir={async () => {
            const name = window.prompt('Nama folder baru:');
            if (!name) return;
            const r = await act(() => api.explorerMkdir(left.sourceId, left.path, name));
            if (r) refresh();
          }}
          onDelete={async () => {
            if (!left.selected) return;
            if (!window.confirm(`Hapus ${left.selected}?`)) return;
            const r = await act(() => api.explorerDelete(left.sourceId, left.selected!));
            if (r) refresh();
          }}
          onRename={async () => {
            if (!left.selected) return;
            const name = window.prompt('Nama baru:', left.selected.split('/').pop() ?? '');
            if (!name) return;
            const parent = left.selected.split('/').slice(0, -1).join('/');
            const r = await act(() => api.explorerRename(left.sourceId, left.selected!, parent ? `${parent}/${name}` : name));
            if (r) refresh();
          }}
          entries={visible(left)}
          totalSize={totalSize(left)}
        />

        <Pane
          title="Tujuan"
          state={right}
          sources={sources}
          onSource={(id) => setRight({ ...right, sourceId: id, path: '' })}
          onOpen={(path) => setRight((p) => ({ ...p, path }))}
          onSelect={(path) => setRight((p) => ({ ...p, selected: path }))}
          onRefresh={() => listDir(right).then(setRight)}
          onMkdir={async () => {
            const name = window.prompt('Nama folder baru:');
            if (!name) return;
            const r = await act(() => api.explorerMkdir(right.sourceId, right.path, name));
            if (r) refresh();
          }}
          onDelete={async () => {
            if (!right.selected) return;
            if (!window.confirm(`Hapus ${right.selected}?`)) return;
            const r = await act(() => api.explorerDelete(right.sourceId, right.selected!));
            if (r) refresh();
          }}
          onRename={async () => {
            if (!right.selected) return;
            const name = window.prompt('Nama baru:', right.selected.split('/').pop() ?? '');
            if (!name) return;
            const parent = right.selected.split('/').slice(0, -1).join('/');
            const r = await act(() => api.explorerRename(right.sourceId, right.selected!, parent ? `${parent}/${name}` : name));
            if (r) refresh();
          }}
          entries={visible(right)}
          totalSize={totalSize(right)}
        />
      </div>

      <div className="card" style={{ marginTop: 14, display: 'flex', alignItems: 'center', gap: 12 }}>
        <button className="btn primary" onClick={() => transfer(false)}>
          <IconArrowRight /> Salin ke panel kanan
        </button>
        <button className="btn" onClick={() => transfer(true)}>
          Pindahkan (hapus asal)
        </button>
        <div className="search" style={{ maxWidth: 280 }}>
          <input
            type="text"
            placeholder="Saring nama file…"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
        </div>
        <div className="card-sub" style={{ marginLeft: 'auto' }}>
          {left.selected ? `Dipilih: ${left.selected}` : 'Pilih file di panel kiri lalu transfer ke kanan'}
        </div>
      </div>
    </>
  );
}

function Pane({
  title,
  state,
  sources,
  onSource,
  onOpen,
  onSelect,
  onRefresh,
  onMkdir,
  onDelete,
  onRename,
  entries,
  totalSize,
}: {
  title: string;
  state: PaneState;
  sources: Source[];
  onSource: (id: string) => void;
  onOpen: (path: string) => void;
  onSelect: (path: string) => void;
  onRefresh: () => void;
  onMkdir: () => void;
  onDelete: () => void;
  onRename: () => void;
  entries: Entry[];
  totalSize: number;
}) {
  const crumbs = useMemo(() => {
    const parts = state.path ? state.path.split('/') : [];
    const out: { label: string; path: string }[] = [{ label: 'root', path: '' }];
    let acc = '';
    for (const p of parts) {
      acc = acc ? `${acc}/${p}` : p;
      out.push({ label: p, path: acc });
    }
    return out;
  }, [state.path]);

  return (
    <div className="pane">
      <div className="pane-head">
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          <b style={{ fontSize: 12.5 }}>{title}</b>
          <select value={state.sourceId} onChange={(e) => onSource(e.target.value)} style={{ flex: 1 }}>
            {sources.length === 0 && <option value="">— belum ada sumber —</option>}
            {sources.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name} · {s.kind}
              </option>
            ))}
          </select>
        </div>
        <div className="crumbs">
          {crumbs.map((c, i) => (
            <span key={c.path} style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
              {i > 0 && <IconChevron size={11} />}
              <button onClick={() => onOpen(c.path)}>{c.label}</button>
            </span>
          ))}
        </div>
        <div style={{ display: 'flex', gap: 6 }}>
          <button className="btn sm" onClick={onRefresh} title="Muat ulang">
            <IconRefresh size={13} />
          </button>
          <button className="btn sm" onClick={onMkdir} title="Folder baru">
            <IconPlus size={13} />
          </button>
          <button className="btn sm" onClick={onRename} title="Ganti nama">
            Ganti nama
          </button>
          <button className="btn sm danger" onClick={onDelete} title="Hapus">
            <IconTrash size={13} />
          </button>
        </div>
      </div>
      <div className="pane-body">
        {entries.length === 0 ? (
          <Empty title="Folder kosong" hint="Tidak ada entri pada lokasi ini." />
        ) : (
          <>
            <div className="file-row" style={{ color: 'var(--muted)', fontSize: 10.5, letterSpacing: 0.8 }}>
              <span />
              <span>NAMA</span>
              <span style={{ textAlign: 'right' }}>UKURAN</span>
              <span style={{ textAlign: 'right' }}>DIUBAH</span>
              <span style={{ textAlign: 'right' }}>SALINAN</span>
            </div>
            {entries.map((e) => (
              <div
                key={e.path}
                className={`file-row ${state.selected === e.path ? 'sel' : ''}`}
                onClick={() => (e.is_dir ? onOpen(e.path) : onSelect(e.path))}
                onDoubleClick={() => (e.is_dir ? onOpen(e.path) : undefined)}
              >
                <span style={{ color: e.is_dir ? 'var(--accent)' : 'var(--muted)' }}>
                  {e.is_dir ? <IconFolder size={15} /> : <IconFile size={15} />}
                </span>
                <span className="name" title={e.path}>
                  {e.name}
                </span>
                <span className="size">{e.is_dir ? '—' : bytes(e.size)}</span>
                <span className="date">{when(e.modified_unix)}</span>
                <span className="copies">
                  {e.copies.length > 0 &&
                    e.copies.map((c) => (
                      <span key={c} className={`copy-chip ${e.degraded ? 'miss' : ''}`}>
                        {c}
                      </span>
                    ))}
                </span>
              </div>
            ))}
          </>
        )}
      </div>
      <div className="pane-foot">
        <Badge>{entries.length} item</Badge>
        <span>{bytes(totalSize)}</span>
      </div>
    </div>
  );
}
