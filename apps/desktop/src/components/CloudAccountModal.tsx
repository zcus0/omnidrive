// Form "Tambah akun cloud" — konfigurasi rclone langsung di dalam app.
// Tidak ada terminal yang muncul: OAuth lewat browser, field dinamis dari
// skema provider rclone.
import { useEffect, useMemo, useState } from 'react';
import { api, ProviderInfo, ProviderOption } from '../api';
import { Badge, Field, Modal, useAction, useToast } from './ui';

export interface AuthStatus {
  provider: string;
  url: string | null;
  token: string | null;
  done: boolean;
  error: string | null;
}

export default function CloudAccountModal({
  onClose,
  onSaved,
}: {
  onClose: () => void;
  onSaved: () => void;
}) {
  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const [provider, setProvider] = useState('');
  const [name, setName] = useState('');
  const [values, setValues] = useState<Record<string, string>>({});
  const [task, setTask] = useState<string | null>(null);
  const [auth, setAuth] = useState<AuthStatus | null>(null);
  const { push } = useToast();
  const act = useAction();

  useEffect(() => {
    api
      .rcloneProviders()
      .then((list) => {
        setProviders(list);
        if (list.length > 0) setProvider(list[0].name);
      })
      .catch((e) => push('err', e instanceof Error ? e.message : String(e)));
  }, []);

  const current = useMemo(() => providers.find((p) => p.name === provider), [providers, provider]);

  // Field yang ditampilkan: wajib + yang umum (non-advanced), hide = skip.
  const fields = useMemo(() => {
    if (!current) return [];
    return current.options.filter((o) => !o.advanced && o.name !== 'token');
  }, [current]);

  useEffect(() => {
    if (!provider) return;
    setName((prev) => prev || `${provider}${Date.now() % 1000}`);
    setValues({});
  }, [provider]);

  // Poll status OAuth
  useEffect(() => {
    if (!task) return;
    const t = setInterval(async () => {
      try {
        const s = await api.rcloneAuthorizeStatus(task);
        setAuth(s);
        if (s.token) {
          setValues((v) => ({ ...v, token: s.token as string }));
          setTask(null);
          clearInterval(t);
          push('ok', 'Login berhasil — token tersimpan di formulir');
        } else if (s.error) {
          setTask(null);
          clearInterval(t);
        }
      } catch {
        clearInterval(t);
      }
    }, 900);
    return () => clearInterval(t);
  }, [task]);

  const save = async () => {
    if (!current) return;
    const params: Record<string, string> = {};
    for (const [k, v] of Object.entries(values)) {
      if (v.trim()) params[k] = v.trim();
    }
    const r = await act(
      () => api.rcloneCreateRemote(name.trim(), current.name, params),
      `Remote "${name.trim()}" tersimpan`,
    );
    if (r) {
      onSaved();
      onClose();
    }
  };

  return (
    <Modal
      title="Tambah akun cloud"
      wide
      onClose={onClose}
      footer={
        <>
          {task && (
            <button
              className="btn danger"
              onClick={async () => {
                if (task) await api.rcloneAuthorizeCancel(task).catch(() => undefined);
                setTask(null);
                setAuth(null);
              }}
            >
              Batalkan login
            </button>
          )}
          <button className="btn" onClick={onClose}>
            Tutup
          </button>
          <button className="btn primary" onClick={save} disabled={!current || !name.trim()}>
            Simpan remote
          </button>
        </>
      }
    >
      <div className="grid cols-2">
        <Field label="Provider">
          <select
            value={provider}
            onChange={(e) => setProvider(e.target.value)}
            style={{ maxHeight: 260 }}
          >
            {providers.map((p) => (
              <option key={p.name} value={p.name}>
                {p.name} — {p.description}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Nama remote" hint={'Dipakai sebagai prefix file, mis. "gdrive:"'}>
          <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
      </div>

      {current?.oauth && (
        <div className="alert info" style={{ marginBottom: 14 }}>
          <div style={{ flex: 1 }}>
            <b>Login via browser.</b> Klik tombol di bawah — browser terbuka ke halaman login resmi provider,
            token lalu ditangkap otomatis oleh aplikasi (tanpa terminal).
            {auth?.url && (
              <div style={{ marginTop: 6 }}>
                <button className="btn sm" onClick={() => api.openUrl(auth.url as string)}>
                  Buka halaman login
                </button>
                <div className="path" style={{ marginTop: 5 }}>
                  {auth.url}
                </div>
              </div>
            )}
          </div>
          {task ? (
            <Badge tone="warn">Menunggu login…</Badge>
          ) : (
            <button
              className="btn sm primary"
              onClick={async () => {
                const r = await act(() => api.rcloneAuthorizeStart(current.name));
                if (r) setTask((r as any).task);
              }}
            >
              Masuk dengan browser
            </button>
          )}
        </div>
      )}

      <div className="grid cols-2">
        {fields.map((f: ProviderOption) => (
          <Field key={f.name} label={f.name} hint={f.required ? 'wajib diisi' : undefined}>
            <input
              type={f.is_password ? 'password' : 'text'}
              value={values[f.name] ?? ''}
              placeholder={f.default || f.name}
              onChange={(e) => setValues((v) => ({ ...v, [f.name]: e.target.value }))}
            />
          </Field>
        ))}
      </div>

      {current?.oauth && values.token && (
        <Field label="token" hint="Terisi otomatis setelah login berhasil">
          <textarea readOnly value={values.token} rows={3} style={{ fontFamily: 'var(--mono)', fontSize: 11 }} />
        </Field>
      )}

      {!current && <p className="card-sub">Memuat daftar provider…</p>}
    </Modal>
  );
}
