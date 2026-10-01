'use client';
import { SettingsProvider } from '../../lib/settings';
import { QuickScreen } from '../quickbar';

/** The page of the quick search window (`quick.html`); the main window is `/`. */
export default function QuickPage() {
  return (
    <SettingsProvider>
      <QuickScreen />
    </SettingsProvider>
  );
}
