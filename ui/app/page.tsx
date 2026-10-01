'use client';
import { AnimatePresence, motion as fm } from 'framer-motion';
import { useEffect, useState } from 'react';
import { api, on, type Status } from '../lib/api';
import { fade } from '../lib/motion';
import { ElevationScreen, ErrorScreen, FirstRun, NotInApp } from './screens';
import { SearchScreen } from './search';
import { MOCK } from '../lib/mock';
import { SettingsProvider, useSettings } from '../lib/settings';
import { SetupWizard } from './setup';

export default function Page() {
  return (
    <SettingsProvider>
      <Screens />
    </SettingsProvider>
  );
}

/** First run: the engine waits here until the user has chosen what to index. */
function FirstSetup() {
  const { settings, adopt } = useSettings();
  return (
    <div className="center">
      <SetupWizard first initial={settings} onFinish={async (s) => adopt(await api.finishSetup(s))} />
    </div>
  );
}

function Screens() {
  const [status, setStatus] = useState<Status | null>(null);
  const [inApp, setInApp] = useState(true);

  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window) && !MOCK) {
      setInApp(false);
      return;
    }
    const sub = on.status(setStatus); // subscribe first, then read current state, so no event is missed
    sub.then(() => api.status().then((s) => setStatus((cur) => cur ?? s)));
    return () => void sub.then((u) => u());
  }, []);

  if (!inApp) return <NotInApp />;
  const s = status ?? { state: 'starting' as const };
  const searchable = s.state === 'ready' || s.state === 'rebaselining';

  return (
    <AnimatePresence mode="wait" initial={false}>
      {searchable ? (
        <SearchScreen key="search" status={s} />
      ) : (
        <fm.div key={s.state === 'needsElevation' || s.state === 'error' || s.state === 'setup' ? s.state : 'first'} style={{ height: '100vh', background: 'var(--bg)' }} {...fade}>
          {s.state === 'setup' ? <FirstSetup /> : s.state === 'needsElevation' ? <ElevationScreen /> : s.state === 'error' ? <ErrorScreen message={s.message} /> : <FirstRun status={s} />}
        </fm.div>
      )}
    </AnimatePresence>
  );
}
