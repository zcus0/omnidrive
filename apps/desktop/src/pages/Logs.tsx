import { useEffect, useState } from 'react';
import { api } from '../api';
import { Card, Empty, useAction, useToast } from '../components/ui';
import { IconLogs, IconRefresh } from '../components/icons';

export default function Logs() {
  const [lines, setLines] = useState<string[]>([]);
  const [filter, setFilter] = useState('');
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    const r = await act(() => api.listLogs(500));
    if (r) setLines(r as string[]);
  };

  useEffect(() => {
    load();
  }, []);

  const visible = lines.filter((l) => (filter ? l.toLowerCase().includes(filter.toLowerCase()) : true));

  return (
    <>
      <div className="page-head">
        <div>
          <h2>Dev Logs</h2>
          <p>
            Log aplikasi lengkap hanya tersedia pada tier <b>Dev</b> sesuai desain lisensi. Log tetap ditulis
            ke file di folder data aplikasi.
          </p>
        </div>
        <div className="actions">
          <div className="search">
            <input type="text" placeholder="Saring log…" value={filter} onChange={(e) => setFilter(e.target.value)} />
          </div>
          <button className="btn" onClick={load}>
            <IconRefresh /> Muat ulang
          </button>
        </div>
      </div>

      <Card title={`${visible.length} baris`}>
        {visible.length === 0 ? (
          <Empty
            title="Tidak ada log"
            hint="Log penuh hanya untuk tier Dev. Untuk tier lain, aplikasi tetap menulis log ringkas di file."
            icon={<IconLogs size={26} />}
          />
        ) : (
          <pre
            style={{
              margin: 0,
              whiteSpace: 'pre-wrap',
              background: '#070b14',
              padding: 14,
              borderRadius: 12,
              fontSize: 11.5,
              maxHeight: '62vh',
              overflow: 'auto',
              border: '1px solid var(--border-soft)',
            }}
          >
            {visible.join('\n')}
          </pre>
        )}
      </Card>
    </>
  );
}
