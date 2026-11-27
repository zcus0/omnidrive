import { useEffect, useMemo, useState } from 'react';
import { api, AnalyzerResult, bytes, Pool } from '../api';
import { Badge, Card, Empty, Field, Stat, useAction, useToast } from '../components/ui';
import { Donut, Legend, PALETTE, Sunburst } from '../components/charts';
import { IconAnalyzer, IconRefresh, IconTrash } from '../components/icons';
import { pickFolder } from '../pick';

type Kind = 'local' | 'pool' | 'remote';

/** Extension -> category, mirrors `omnidrive_core::analyzer::category_of`. */
const CATEGORY: Record<string, string> = {
  mp4: 'Video', mkv: 'Video', avi: 'Video', mov: 'Video', wmv: 'Video', flv: 'Video', m4v: 'Video',
  mpg: 'Video', mpeg: 'Video', webm: 'Video',
  mp3: 'Audio', flac: 'Audio', wav: 'Audio', aac: 'Audio', ogg: 'Audio', m4a: 'Audio', wma: 'Audio', opus: 'Audio',
  jpg: 'Image', jpeg: 'Image', png: 'Image', gif: 'Image', bmp: 'Image', webp: 'Image', svg: 'Image',
  heic: 'Image', tiff: 'Image', raw: 'Image',
  pdf: 'Documents', doc: 'Documents', docx: 'Documents', xls: 'Documents', xlsx: 'Documents',
  ppt: 'Documents', pptx: 'Documents', odt: 'Documents', ods: 'Documents', txt: 'Documents',
  md: 'Documents', rtf: 'Documents', epub: 'Documents',
  zip: 'Archives', rar: 'Archives', '7z': 'Archives', tar: 'Archives', gz: 'Archives', bz2: 'Archives',
  xz: 'Archives', iso: 'Archives', dmg: 'Archives',
  rs: 'Code', go: 'Code', ts: 'Code', tsx: 'Code', js: 'Code', jsx: 'Code', py: 'Code', java: 'Code',
  c: 'Code', cpp: 'Code', h: 'Code', cs: 'Code', rb: 'Code', php: 'Code', html: 'Code', css: 'Code',
  json: 'Code', yml: 'Code', yaml: 'Code', toml: 'Code', sh: 'Code',
};

export default function Analyzer() {
  const [pools, setPools] = useState<Pool[]>([]);
  const [kind, setKind] = useState<Kind>('local');
  const [target, setTarget] = useState('');
  const [result, setResult] = useState<AnalyzerResult | null>(null);
  const [running, setRunning] = useState(false);
  const { push } = useToast();
  const act = useAction();

  useEffect(() => {
    api
      .poolList()
      .then(setPools)
      .catch(() => undefined);
  }, []);

  const run = async () => {
    if (!target.trim()) {
      push('err', 'Tentukan lokasi yang ingin dianalisis');
      return;
    }
    setRunning(true);
    try {
      const r = await api.analyzerRun(target.trim(), kind, true);
      setResult(r);
      push('ok', `Analisis selesai: ${r.file_count} file`);
    } catch (e) {
      push('err', e instanceof Error ? e.message : String(e));
    } finally {
      setRunning(false);
    }
  };

  const categories = useMemo(() => {
    if (!result) return [];
    return Object.entries(result.by_category)
      .map(([label, value]) => ({ label, value }))
      .sort((a, b) => b.value - a.value);
  }, [result]);

  /** category -> { extension -> bytes } for the sunburst rings. */
  const sunburst = useMemo(() => {
    if (!result) return {} as Record<string, Record<string, number>>;
    const out: Record<string, Record<string, number>> = {};
    for (const [ext, bytes_] of Object.entries(result.by_ext)) {
      const cat = CATEGORY[ext] ?? 'Other';
      out[cat] = out[cat] ?? {};
      out[cat][ext] = (out[cat][ext] ?? 0) + bytes_;
    }
    return out;
  }, [result]);

  const extSlices = useMemo(() => {
    if (!result) return [];
    return Object.entries(result.by_ext)
      .sort((a, b) => b[1] - a[1])
      .slice(0, 8)
      .map(([label, value], i) => ({ label, value, color: PALETTE[i % PALETTE.length] }));
  }, [result]);

  return (
    <>
      <div className="page-head">
        <div>
          <h2>Analyzer — penggunaan storage</h2>
          <p>
            Sunburst kategori file, file terbesar, duplikat, dan pembersihan. Analisis hanya membaca metadata
            lokal — file cloud tidak diunduh.
          </p>
        </div>
        <div className="actions">
          <button className="btn" onClick={run} disabled={running}>
            <IconRefresh className={running ? 'spin' : undefined} /> {running ? 'Menganalisis…' : 'Jalankan analisis'}
          </button>
        </div>
      </div>

      <Card title="Sumber analisis" className="" >
        <div className="card-body">
          <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap', alignItems: 'flex-end' }}>
            <div style={{ width: 200 }}>
              <Field label="Tipe sumber">
                <select value={kind} onChange={(e) => setKind(e.target.value as Kind)}>
                  <option value="local">Folder lokal</option>
                  <option value="pool">Pool</option>
                  <option value="remote">Cloud remote</option>
                </select>
              </Field>
            </div>
            <div style={{ flex: 1, minWidth: 260 }}>
              <Field label={kind === 'pool' ? 'Pool' : kind === 'remote' ? 'Nama remote' : 'Folder'}>
                {kind === 'pool' ? (
                  <select value={target} onChange={(e) => setTarget(e.target.value)}>
                    <option value="">— pilih pool —</option>
                    {pools.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </select>
                ) : (
                  <div style={{ display: 'flex', gap: 7 }}>
                    <input type="text" value={target} onChange={(e) => setTarget(e.target.value)} placeholder="D:\Media" />
                    {kind === 'local' && (
                      <button
                        className="btn"
                        onClick={async () => {
                          const picked = await pickFolder('Pilih folder');
                          if (picked) setTarget(picked);
                        }}
                      >
                        <IconAnalyzer size={14} />
                      </button>
                    )}
                  </div>
                )}
              </Field>
            </div>
          </div>
        </div>
      </Card>

      {!result ? (
        <Card>
          <Empty
            title="Belum ada hasil"
            hint="Pilih sumber lalu jalankan analisis untuk melihat sunburst kategori, file terbesar, dan duplikat."
            icon={<IconAnalyzer size={28} />}
          />
        </Card>
      ) : (
        <>
          <div className="grid cols-4" style={{ margin: '14px 0' }}>
            <Stat label="Total ukuran" value={bytes(result.total_bytes)} tone="accent" />
            <Stat label="Jumlah file" value={result.file_count.toLocaleString()} />
            <Stat
              label="Duplikat"
              value={result.duplicates.length}
              tone={result.duplicates.length ? 'amber' : 'green'}
              hint={`${bytes(result.reclaimable_bytes)} bisa dihemat`}
            />
            <Stat label="Kategori" value={Object.keys(result.by_category).length} />
          </div>

          <div className="grid cols-2">
            <Card title="Sunburst kategori" subtitle="Cincin luar = tipe file">
              <div style={{ display: 'flex', gap: 16, alignItems: 'center', flexWrap: 'wrap' }}>
                <Sunburst categories={sunburst} size={230} />
                <Legend data={categories.map((c, i) => ({ ...c, color: PALETTE[i % PALETTE.length] }))} />
              </div>
            </Card>

            <Card title="Distribusi tipe file">
              <div style={{ display: 'flex', gap: 16, alignItems: 'center', flexWrap: 'wrap' }}>
                <Donut
                  data={extSlices}
                  size={190}
                  center={
                    <div>
                      <div style={{ fontSize: 20, fontWeight: 700 }}>{bytes(result.total_bytes)}</div>
                      <div style={{ fontSize: 11, color: 'var(--muted)' }}>total</div>
                    </div>
                  }
                />
                <Legend data={extSlices} />
              </div>
            </Card>
          </div>

          <div className="grid cols-2" style={{ marginTop: 14 }}>
            <Card title="File terbesar" subtitle="50 file teratas">
              <table className="tbl">
                <thead>
                  <tr>
                    <th>File</th>
                    <th className="num">Ukuran</th>
                  </tr>
                </thead>
                <tbody>
                  {result.largest.map((f) => (
                    <tr key={f.path}>
                      <td className="path">{f.path}</td>
                      <td className="num">{bytes(f.size)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </Card>

            <Card
              title="Duplikat"
              subtitle={`${result.duplicates.length} grup · ${bytes(result.reclaimable_bytes)} bisa dihemat`}
            >
              {result.duplicates.length === 0 ? (
                <Empty title="Tidak ada duplikat" hint="Semua file unik berdasarkan hash SHA-256." />
              ) : (
                <>
                  <table className="tbl">
                    <thead>
                      <tr>
                        <th>File</th>
                        <th className="num">Jumlah</th>
                        <th className="num">Ukuran</th>
                      </tr>
                    </thead>
                    <tbody>
                      {result.duplicates.slice(0, 40).map((d, i) => (
                        <tr key={i}>
                          <td className="path">{d.files.slice(0, 2).join(' · ')}</td>
                          <td className="num">
                            <Badge tone="warn">x{d.count}</Badge>
                          </td>
                          <td className="num">{bytes(d.size)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                  {kind === 'pool' && (
                    <div style={{ display: 'flex', gap: 8, marginTop: 12, flexWrap: 'wrap' }}>
                      <button
                        className="btn"
                        onClick={async () => {
                          if (!window.confirm('Hapus salinan duplikat yang melebihi level duplikasi pool?')) return;
                          const r = await act(() => api.analyzerRemoveDuplicates(target));
                          if (r) {
                            push('ok', `${(r as any).removed} salinan berlebih dihapus`);
                            run();
                          }
                        }}
                      >
                        <IconTrash /> Bersihkan salinan berlebih
                      </button>
                      <button
                        className="btn danger"
                        onClick={async () => {
                          if (
                            !window.confirm(
                              'Hapus file identik yang tersimpan di lokasi berbeda? Salinan pertama di setiap grup akan dipertahankan.',
                            )
                          )
                            return;
                          const r = await act(() => api.analyzerRemoveDuplicatePaths(target));
                          if (r) {
                            push('ok', `${(r as any).removed} duplikat dihapus (${bytes((r as any).freed_bytes)} dihemat)`);
                            run();
                          }
                        }}
                      >
                        <IconTrash /> Hapus duplikat di lokasi lain
                      </button>
                    </div>
                  )}
                </>
              )}
            </Card>
          </div>
        </>
      )}
    </>
  );
}
