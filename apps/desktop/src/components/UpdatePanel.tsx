// Alur pembaruan in-app: cek versi → unduh + verifikasi signature → pasang →
// mulai ulang. Tidak perlu uninstall/install ulang manual.
import { useState } from 'react';
import { api } from '../api';
import { Badge, Card, useAction, useToast } from './ui';
import { IconRefresh, IconShield } from '../components/icons';

type UpdateInfo = {
  version: string;
  currentVersion: string;
  date: string | null;
  body: string | null;
};

export default function UpdatePanel() {
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [progress, setProgress] = useState<number | null>(null);
  const [ready, setReady] = useState(false);
  const { push } = useToast();
  const act = useAction();

  const check = async () => {
    setProgress(null);
    setReady(false);
    try {
      const { check } = await import('@tauri-apps/plugin-updater');
      const update = await check();
      if (!update) {
        setInfo(null);
        push('ok', 'Aplikasi sudah versi terbaru.');
        return;
      }
      setInfo({
        version: update.version,
        currentVersion: update.currentVersion,
        date: update.date ?? null,
        body: update.body ?? null,
      });
      push('ok', `Pembaruan ${update.version} tersedia`);
    } catch (e) {
      // jujur: kalau endpoint belum ada / jaringan gagal, tampilkan alasannya
      push('err', `Gagal memeriksa pembaruan: ${e instanceof Error ? e.message : String(e)}`);
    }
  };

  const install = async () => {
    setProgress(0);
    try {
      const { check } = await import('@tauri-apps/plugin-updater');
      const update = await check();
      if (!update) {
        push('ok', 'Tidak ada pembaruan yang perlu dipasang.');
        return;
      }
      let downloaded = 0;
      let total = 0;
      await update.downloadAndInstall((event) => {
        switch (event.event) {
          case 'Started':
            total = event.data.contentLength ?? 0;
            setProgress(0);
            break;
          case 'Progress':
            downloaded += event.data.chunkLength;
            setProgress(total > 0 ? Math.min(100, (downloaded / total) * 100) : 0);
            break;
          case 'Finished':
            setProgress(100);
            break;
        }
      });
      setReady(true);
      push('ok', 'Pembaruan terpasang — mulai ulang aplikasi untuk memakai versi baru.');
    } catch (e) {
      setProgress(null);
      push('err', `Gagal memasang pembaruan: ${e instanceof Error ? e.message : String(e)}`);
    }
  };

  const relaunch = async () => {
    try {
      const { relaunch } = await import('@tauri-apps/plugin-process');
      await relaunch();
    } catch (e) {
      push('err', `Gagal memulai ulang: ${e instanceof Error ? e.message : String(e)}`);
    }
  };

  return (
    <Card
      title="Pembaruan aplikasi"
      subtitle="Pembaruan diambil langsung dari GitHub Releases, diverifikasi tanda tangannya, lalu dipasang di atas versi yang ada — data pengguna tetap utuh."
      actions={
        <>
          <button className="btn sm" onClick={check}>
            <IconRefresh /> Periksa pembaruan
          </button>
          {ready && (
            <button className="btn sm primary" onClick={relaunch}>
              Mulai ulang sekarang
            </button>
          )}
        </>
      }
    >
      {info ? (
        <div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10, marginBottom: 10 }}>
            <Badge tone="violet">v{info.version}</Badge>
            <span className="card-sub">versi sekarang: v{info.currentVersion}</span>
            {info.date && <span className="card-sub">· {new Date(info.date).toLocaleDateString()}</span>}
          </div>
          {info.body && (
            <pre
              style={{
                whiteSpace: 'pre-wrap',
                background: '#0a1120',
                padding: 12,
                borderRadius: 10,
                fontSize: 11.5,
                marginBottom: 12,
              }}
            >
              {info.body}
            </pre>
          )}
          {progress !== null && (
            <div className="progress" style={{ marginBottom: 12 }}>
              <i style={{ width: `${progress}%` }} />
            </div>
          )}
          {ready ? (
            <div className="alert">
              <IconShield />
              <div>
                Pembaruan terpasang. Klik &quot;Mulai ulang sekarang&quot; — aplikasi ditutup dan dibuka kembali
                dengan versi baru. Pool, mount, dan job sync Anda tidak hilang.
              </div>
            </div>
          ) : (
            <button className="btn primary" onClick={install} disabled={progress !== null}>
              {progress !== null ? `Mengunduh… ${progress.toFixed(0)}%` : 'Unduh & pasang pembaruan'}
            </button>
          )}
        </div>
      ) : (
        <p className="card-sub">
          Belum ada pemeriksaan. Klik &quot;Periksa pembaruan&quot; untuk melihat versi terbaru di GitHub Releases.
          Bila versi ini sudah paling baru, aplikasi akan mengatakannya.
        </p>
      )}
    </Card>
  );
}
