// Tema: dark / light / high-contrast / mengikuti sistem.
import { createContext, useContext, useEffect, useMemo, useState } from 'react';

export type ThemeChoice = 'system' | 'dark' | 'light' | 'contrast';

const ThemeCtx = createContext<{ choice: ThemeChoice; setChoice: (t: ThemeChoice) => void }>({
  choice: 'system',
  setChoice: () => {},
});

const STORAGE_KEY = 'omnidrive.theme';

function systemTheme(): 'dark' | 'light' {
  if (typeof window === 'undefined' || !window.matchMedia) return 'dark';
  return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
}

export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const [choice, setChoiceState] = useState<ThemeChoice>(() => {
    try {
      const saved = localStorage.getItem(STORAGE_KEY);
      if (saved === 'system' || saved === 'dark' || saved === 'light' || saved === 'contrast') return saved;
    } catch {
      /* localStorage tidak tersedia */
    }
    return 'system';
  });

  useEffect(() => {
    const apply = () => {
      const effective = choice === 'system' ? systemTheme() : choice;
      document.documentElement.setAttribute('data-theme', effective);
    };
    apply();
    if (choice !== 'system' || !window.matchMedia) return;
    const mq = window.matchMedia('(prefers-color-scheme: light)');
    const onChange = () => apply();
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, [choice]);

  const value = useMemo(
    () => ({
      choice,
      setChoice: (t: ThemeChoice) => {
        setChoiceState(t);
        try {
          localStorage.setItem(STORAGE_KEY, t);
        } catch {
          /* ignore */
        }
      },
    }),
    [choice],
  );

  return <ThemeCtx.Provider value={value}>{children}</ThemeCtx.Provider>;
}

export function useTheme() {
  return useContext(ThemeCtx);
}
