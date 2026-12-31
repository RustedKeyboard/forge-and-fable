import { useEffect, useState } from 'react';
import { Download, RefreshCw, Share, X } from 'lucide-react';
import { isIosSafari, isPwaStandalone, isTauriRuntime } from '../../lib/pwa/platform';

const DISMISS_KEY = 'ff_ios_install_banner_dismissed_v1';

interface PwaUpdateEventDetail {
  applyUpdate: () => Promise<void>;
}

export function IosInstallBanner() {
  const [showIosGuide, setShowIosGuide] = useState(false);
  const [applyUpdateFn, setApplyUpdateFn] = useState<(() => Promise<void>) | null>(null);
  const [updating, setUpdating] = useState(false);

  useEffect(() => {
    if (isTauriRuntime()) return;

    if (isIosSafari() && !isPwaStandalone()) {
      try {
        if (!window.localStorage.getItem(DISMISS_KEY)) {
          setShowIosGuide(true);
        }
      } catch {
        setShowIosGuide(true);
      }
    }

    const onUpdateAvailable = (ev: Event) => {
      const detail = (ev as CustomEvent<PwaUpdateEventDetail>).detail;
      if (detail?.applyUpdate) {
        setApplyUpdateFn(() => detail.applyUpdate);
      }
    };

    window.addEventListener('ff:pwa-update-available', onUpdateAvailable);
    return () => {
      window.removeEventListener('ff:pwa-update-available', onUpdateAvailable);
    };
  }, []);

  function dismissIosGuide() {
    setShowIosGuide(false);
    try {
      window.localStorage.setItem(DISMISS_KEY, '1');
    } catch {
      // ignore storage errors in private browsing
    }
  }

  async function handleReloadUpdate() {
    if (!applyUpdateFn) return;
    setUpdating(true);
    try {
      await applyUpdateFn();
    } catch {
      window.location.reload();
    }
  }

  if (!showIosGuide && !applyUpdateFn) return null;

  return (
    <div className="space-y-0">
      {applyUpdateFn && (
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-amber-500/40 bg-amber-950/75 px-3 py-2 text-xs text-amber-100">
          <div className="flex items-center gap-2 min-w-0">
            <Download className="h-3.5 w-3.5 shrink-0 text-amber-400" />
            <span>A new version of Forge &amp; Fable is ready offline.</span>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              disabled={updating}
              onClick={() => void handleReloadUpdate()}
              className="inline-flex items-center gap-1 rounded-md bg-amber-500 px-2.5 py-1 text-[11px] font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
            >
              <RefreshCw className={`h-3 w-3 ${updating ? 'animate-spin' : ''}`} />
              {updating ? 'Updating...' : 'Reload'}
            </button>
            <button
              type="button"
              onClick={() => setApplyUpdateFn(null)}
              aria-label="Dismiss update notice"
              className="rounded-md p-1 text-amber-300/80 hover:bg-amber-500/20 hover:text-amber-100"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      )}

      {showIosGuide && (
        <div className="flex items-center justify-between gap-2 border-b border-obsidian-700 bg-obsidian-900/95 px-3 py-2 text-[11px] text-parchment-200">
          <div className="flex items-center gap-2 min-w-0 leading-snug">
            <Share className="h-3.5 w-3.5 shrink-0 text-amber-400" />
            <span>
              <strong className="text-parchment-50">Install on iPhone/iPad:</strong> Tap Safari&apos;s{' '}
              <span className="font-semibold text-amber-300">Share</span> button, then{' '}
              <span className="font-semibold text-amber-300">Add to Home Screen</span> for full-screen
              play &amp; protected saves.
            </span>
          </div>
          <button
            type="button"
            onClick={dismissIosGuide}
            aria-label="Dismiss install hint"
            className="shrink-0 rounded-md p-1 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}
    </div>
  );
}
