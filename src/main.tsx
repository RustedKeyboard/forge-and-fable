import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { registerSW } from 'virtual:pwa-register';
import './index.css';
import App from './App';
import { isTauriRuntime, requestPersistentStorage } from './lib/pwa/platform';

if (!isTauriRuntime()) {
  void requestPersistentStorage();

  const updateSW = registerSW({
    immediate: true,
    onNeedRefresh() {
      window.dispatchEvent(
        new CustomEvent('ff:pwa-update-available', {
          detail: {
            applyUpdate: () => updateSW(true),
          },
        }),
      );
    },
    onRegisterError(err: unknown) {
      console.warn('[Forge & Fable PWA] Service worker registration skipped:', err);
    },
  });
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
