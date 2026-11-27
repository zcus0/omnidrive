import { useEffect, useState } from 'react';
import { api, AppInfo, when } from '../api';
import { Badge, Card, Field, Stat, useAction, useToast } from '../components/ui';
import { IconLicense, IconShield } from '../components/icons';

const FEATURE_ROWS: { key: string; label: string; hint: string }[] = [
  { key: 'encryption', label: 'Enkripsi CloudDrive (AES-256)', hint: 'Enkripsi client-side dengan KDF Argon2id' },
  { key: 'scheduler', label: 'Scheduler & cron', hint: 'Penjadwalan job sinkronisasi' },
  { key: 'sync_full', label: 'Sync penuh', hint: 'Mirror / Bidirectional / Backup' },
  { key: 'analyzer_write', label: 'Analyzer write (cleanup)', hint: 'Hapus duplikat langsung dari analyzer' },
  { key: 'hybrid_pool', label: 'Hybrid pool', hint: 'Gabungkan pool lokal dan cluster cloud' },
  { key: 'remote_control', label: 'Remote control LAN', hint: 'Kelola dari perangkat lain di jaringan' },
  { key: 'logs', label: 'Log lengkap', hint: 'Akses penuh ke log aplikasi' },
  { key: 'priority_updates', label: 'Priority updates', hint: 'Channel update lebih cepat' },
];

export default function License() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [key, setKey] = useState('');
  const { push } = useToast();
  const act = useAction();

  const load = async () => {
    try {
      setInfo(await api.appInfo());
    } catch (e) {
      push('err', e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    load();
  }, []);

  const tier = info?.tier ?? 'FREE';
  const gold = tier === 'VIP' || tier === 'DEV';

  return (
    <>
      <div className="page-head">
        <div>
          <h2>License</h2>
          <p>Tier aktif, fitur yang tersedia, batas penggunaan, dan aktivasi kunci lisensi.</p>
        </div>
      </div>

      <div className="grid cols-4" style={{ marginBottom: 14 }}>
        <Stat label="Tier aktif" value={tier} tone={gold ? 'amber' : 'accent'} hint={`sumber: ${info?.source ?? '—'}`} />
        <Stat
          label="Masa berlaku"
          value={info?.expiry_unix ? when(info.expiry_unix) : 'Selamanya'}
          tone={info?.expiry_unix ? 'amber' : 'green'}
        />
        <Stat label="Perangkat" value={info?.device_limit ?? 1} hint="maksimum device" />
        <Stat
          label="Trial"
          value={info?.source === 'trial' ? 'Aktif' : '—'}
          tone={info?.source === 'trial' ? 'green' : undefined}
          hint="14 hari sejak pemakaian pertama"
        />
      </div>

      <Card
        title="Aktivasi lisensi"
        subtitle="Format kunci: OMNI-<TIER>-<expiry>-<devices>-<signature>"
      >
        <div style={{ display: 'flex', gap: 9, alignItems: 'flex-end' }}>
          <div style={{ flex: 1 }}>
            <Field label="Kunci lisensi">
              <input
                type="text"
                value={key}
                onChange={(e) => setKey(e.target.value)}
                placeholder="OMNI-PREMIUM-1790000000-2-xxxxxxxx"
              />
            </Field>
          </div>
          <button
            className="btn primary"
            onClick={async () => {
              if (!key.trim()) {
                push('err', 'Masukkan kunci lisensi');
                return;
              }
              const r = await act(() => api.activateLicense(key.trim()));
              if (r) {
                push('ok', `Lisensi diaktifkan: ${(r as any).tier}`);
                setKey('');
                load();
              }
            }}
          >
            <IconShield /> Aktivasi
          </button>
        </div>
      </Card>

      <Card title="Fitur per tier" className="" >
        <div className="card-body">
          <table className="tbl">
            <thead>
              <tr>
                <th>Fitur</th>
                <th className="num">Free</th>
                <th className="num">Trial</th>
                <th className="num">Premium</th>
                <th className="num">VIP</th>
                <th className="num">Dev</th>
              </tr>
            </thead>
            <tbody>
              {FEATURE_ROWS.map((row) => (
                <tr key={row.key}>
                  <td>
                    <b>{row.label}</b>
                    <div className="muted">{row.hint}</div>
                  </td>
                  {(['FREE', 'TRIAL', 'PREMIUM', 'VIP', 'DEV'] as const).map((t) => (
                    <td className="num" key={t}>
                      <FeatureCell tier={t} feature={row.key} current={tier} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Card>

      <Card title="Batas penggunaan tier aktif" className="" >
        <div className="card-body">
          <dl className="kv">
            <dt>Pool</dt>
            <dd>{info?.limits.max_pools ?? 'Tak terbatas'}</dd>
            <dt>Cluster</dt>
            <dd>{info?.limits.max_clusters ?? 'Tak terbatas'}</dd>
            <dt>Akun per cluster</dt>
            <dd>{info?.limits.max_accounts_per_cluster ?? 'Tak terbatas'}</dd>
            <dt>Mount aktif</dt>
            <dd>{info?.limits.max_mounts ?? 'Tak terbatas'}</dd>
            <dt>Transfer simultan</dt>
            <dd>{info?.limits.max_simultaneous_transfers ?? 'Tak terbatas'}</dd>
            <dt>Device</dt>
            <dd>{info?.limits.max_devices ?? 'Tak terbatas'}</dd>
            <dt>Analyzer</dt>
            <dd>{info?.limits.analyzer_read_only ? 'Read-only' : 'Read & write'}</dd>
          </dl>
          <p className="card-sub" style={{ marginTop: 12 }}>
            <IconLicense size={13} /> Kunci lisensi diverifikasi secara lokal di dalam aplikasi — tidak ada
            koneksi ke server unob.
          </p>
        </div>
      </Card>
    </>
  );
}

function FeatureCell({
  tier,
  feature,
  current,
}: {
  tier: string;
  feature: string;
  current: string;
}) {
  const matrix: Record<string, Record<string, boolean>> = {
    encryption: { FREE: false, TRIAL: true, PREMIUM: true, VIP: true, DEV: true },
    scheduler: { FREE: false, TRIAL: true, PREMIUM: true, VIP: true, DEV: true },
    sync_full: { FREE: false, TRIAL: true, PREMIUM: true, VIP: true, DEV: true },
    analyzer_write: { FREE: false, TRIAL: true, PREMIUM: true, VIP: true, DEV: true },
    hybrid_pool: { FREE: false, TRIAL: false, PREMIUM: false, VIP: true, DEV: true },
    remote_control: { FREE: false, TRIAL: false, PREMIUM: false, VIP: true, DEV: true },
    logs: { FREE: false, TRIAL: false, PREMIUM: false, VIP: false, DEV: true },
    priority_updates: { FREE: false, TRIAL: false, PREMIUM: false, VIP: true, DEV: true },
  };
  const on = matrix[feature]?.[tier] ?? false;
  const isCurrent = tier === current;
  return (
    <span style={{ display: 'inline-flex', justifyContent: 'flex-end', width: '100%' }}>
      <Badge tone={on ? 'ok' : 'default'}>
        {on ? '✓' : '—'}
        {isCurrent ? ' •' : ''}
      </Badge>
    </span>
  );
}
