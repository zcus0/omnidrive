// Native folder/file picker (Tauri dialog plugin) with a graceful fallback:
// when the plugin is unavailable the caller falls back to typing the path.
export async function pickFolder(title = 'Pilih folder'): Promise<string | null> {
  try {
    const mod: any = await import('@tauri-apps/plugin-dialog');
    const res = await mod.open({ directory: true, multiple: false, title });
    return typeof res === 'string' ? res : null;
  } catch {
    return null;
  }
}

export async function pickFile(title = 'Pilih file'): Promise<string | null> {
  try {
    const mod: any = await import('@tauri-apps/plugin-dialog');
    const res = await mod.open({ directory: false, multiple: false, title });
    return typeof res === 'string' ? res : null;
  } catch {
    return null;
  }
}
