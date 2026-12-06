export type SearchProvider = "google" | "brave";

export type ActiveOverlay = "sidebar" | "downloads" | "extensions" | "menu";

export type DownloadStatus = "in-progress" | "completed" | "cancelled" | "failed";

export type DetachSide = "left" | "right";

export type TabPageKind = "new-tab" | "web" | "downloads" | "pdf-viewer";

export type ShellPage =
  | { kind: "new-tab" }
  | { kind: "web" }
  | { kind: "downloads" }
  | { kind: "pdf-viewer"; path: string; filename: string; pageCount: number };

export type ConnectionSecurity =
  | "neutral"
  | "secure"
  | "local"
  | "insecure"
  | "tls-error"
  | "load-error";

export interface ViewportMetrics {
  width: number;
  height: number;
  scale_factor: number;
}

export interface LogicalRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface NavigationSnapshot {
  url: string;
  title: string;
  isLoading: boolean;
  loadProgress: number;
  canGoBack: boolean;
  canGoForward: boolean;
  security: ConnectionSecurity;
  errorSummary: string | null;
  searchProvider: SearchProvider;
}

export interface DownloadRecord {
  id: number;
  filename: string;
  url: string;
  destination: string | null;
  receivedBytes: number;
  totalBytes: number | null;
  progress: number;
  status: DownloadStatus;
  error: string | null;
  startedAtMs: number;
  completedAtMs: number | null;
  speedBytesPerSec: number;
  etaSeconds: number | null;
  fileExists: boolean;
}

export interface BrowserTab {
  id: number;
  title: string;
  pageKind: TabPageKind;
}

export interface ShellSnapshot {
  revision: number;
  toolsVisible: boolean;
  toolsSurfaceVisible: boolean;
  activeTab: number;
  tabs: BrowserTab[];
  isNewTab: boolean;
  activePage: ShellPage;
  activeOverlay: ActiveOverlay | null;
  sidebarOpen: boolean;
  sidebarSurfaceVisible: boolean;
  activePopup: ActiveOverlay | null;
  popupSurfaceVisible: boolean;
  viewport: ViewportMetrics;
  topbarRect: LogicalRect;
  contentRect: LogicalRect;
  sidebarRect: LogicalRect;
  popupRect: LogicalRect;
  navigation: NavigationSnapshot;
  downloads: DownloadRecord[];
  hasActiveDownload: boolean;
  aggregateDownloadProgress: number;
  wallpaperCount: number;
}

export interface FocusDirective {
  target: string;
}
