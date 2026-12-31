export type PersistentStorageStatus = 'persisted' | 'not_persisted' | 'unsupported';

export function isTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    Boolean((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__)
  );
}

export function isPwaStandalone(): boolean {
  if (typeof window === 'undefined' || isTauriRuntime()) return false;
  const nav = window.navigator as Navigator & { standalone?: boolean };
  return (
    nav.standalone === true ||
    window.matchMedia?.('(display-mode: standalone)').matches === true
  );
}

export function isIosDevice(): boolean {
  if (typeof window === 'undefined' || typeof navigator === 'undefined') return false;
  const ua = navigator.userAgent || '';
  const isClassicIos = /iPad|iPhone|iPod/i.test(ua);
  // iPadOS 13+ reports Macintosh UA with touch points
  const isIpadOs =
    navigator.platform === 'MacIntel' &&
    typeof navigator.maxTouchPoints === 'number' &&
    navigator.maxTouchPoints > 1;
  return isClassicIos || isIpadOs;
}

export function isIosSafari(): boolean {
  if (!isIosDevice() || isTauriRuntime() || isPwaStandalone()) return false;
  const ua = navigator.userAgent || '';
  const isWebKit = /WebKit/i.test(ua);
  const isOtherIosBrowser = /CriOS|FxiOS|EdgiOS|OPiOS|DuckDuckGo/i.test(ua);
  return isWebKit && !isOtherIosBrowser;
}

export function supportsNativeLocalModels(): boolean {
  return isTauriRuntime();
}

export function supportsNativeMultiplayer(): boolean {
  return isTauriRuntime();
}

export function getRuntimeLabel(): string {
  if (isTauriRuntime()) return 'Tauri Desktop/Mobile';
  if (isPwaStandalone()) return isIosDevice() ? 'iOS Standalone PWA' : 'Installed PWA';
  return isIosDevice() ? 'iOS Web App' : 'Web PWA';
}

export function supportsWebShareFiles(): boolean {
  if (typeof navigator === 'undefined') return false;
  return typeof navigator.share === 'function' && typeof navigator.canShare === 'function';
}

export async function requestPersistentStorage(): Promise<PersistentStorageStatus> {
  if (
    typeof navigator === 'undefined' ||
    !navigator.storage ||
    typeof navigator.storage.persist !== 'function'
  ) {
    return 'unsupported';
  }
  try {
    const already =
      typeof navigator.storage.persisted === 'function'
        ? await navigator.storage.persisted()
        : false;
    if (already) return 'persisted';
    const granted = await navigator.storage.persist();
    return granted ? 'persisted' : 'not_persisted';
  } catch {
    return 'unsupported';
  }
}

export async function getPersistentStorageStatus(): Promise<PersistentStorageStatus> {
  if (
    typeof navigator === 'undefined' ||
    !navigator.storage ||
    typeof navigator.storage.persisted !== 'function'
  ) {
    return 'unsupported';
  }
  try {
    return (await navigator.storage.persisted()) ? 'persisted' : 'not_persisted';
  } catch {
    return 'unsupported';
  }
}
