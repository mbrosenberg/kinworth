export type ThemeName = "light" | "dark";

export const THEME_STORAGE_KEY = "kinworth-theme";

export function isThemeName(value: string | null | undefined): value is ThemeName {
  return value === "light" || value === "dark";
}

/** Stored light/dark wins; otherwise follow the OS preference. */
export function resolveTheme(stored: string | null | undefined, prefersDark: boolean): ThemeName {
  if (isThemeName(stored)) {
    return stored;
  }
  return prefersDark ? "dark" : "light";
}

export function readStoredTheme(storage: Pick<Storage, "getItem"> | null = defaultStorage()): ThemeName | null {
  if (!storage) {
    return null;
  }
  try {
    const value = storage.getItem(THEME_STORAGE_KEY);
    return isThemeName(value) ? value : null;
  } catch {
    return null;
  }
}

export function writeStoredTheme(
  theme: ThemeName,
  storage: Pick<Storage, "setItem"> | null = defaultStorage(),
): void {
  if (!storage) {
    return;
  }
  try {
    storage.setItem(THEME_STORAGE_KEY, theme);
  } catch {
    // Ignore quota or private-mode failures; the in-memory theme still applies.
  }
}

export function prefersDarkScheme(
  media: Pick<MediaQueryList, "matches"> | null = defaultMedia(),
): boolean {
  return media?.matches === true;
}

export function applyTheme(theme: ThemeName, root: HTMLElement | null = defaultRoot()): void {
  if (!root) {
    return;
  }
  root.classList.toggle("dark", theme === "dark");
  root.style.colorScheme = theme;
}

export function readResolvedTheme(): ThemeName {
  return resolveTheme(readStoredTheme(), prefersDarkScheme());
}

function defaultStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

function defaultMedia(): MediaQueryList | null {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return null;
  }
  return window.matchMedia("(prefers-color-scheme: dark)");
}

function defaultRoot(): HTMLElement | null {
  return typeof document === "undefined" ? null : document.documentElement;
}
