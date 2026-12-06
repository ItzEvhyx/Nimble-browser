export type SearchProvider = "google" | "brave";

export interface AddressSuggestion {
  id: string;
  kind: "open-tab" | "history" | "quick-site" | "pinned-project" | "search";
  title: string;
  url: string | null;
  displayUrl: string;
  faviconDataUrl: string | null;
  tabId: number | null;
  searchQuery: string | null;
}

export interface AddressSuggestionsResult {
  generation: number;
  tabId: number;
  workspaceId: string | null;
  items: AddressSuggestion[];
}

export interface WallpaperState {
  mode: "defaults" | "custom";
  activeAsset: { id: string; source: "default" | "custom"; label: string } | null;
  defaultsCount: number;
  recentUploads: WallpaperUpload[];
  selectedCustomId: string | null;
  drawGeneration: number;
}

export interface WallpaperUpload {
  id: string;
  filename: string;
  addedAtMs: number;
}

export type WallpaperAction =
  | { kind: "use-defaults" | "upload-custom" | "clear-custom-cache" }
  | { kind: "select-custom" | "remove-custom"; id: string };

export interface LinkQrDialogState {
  url: string;
  pngDataUrl: string;
  originatingTabId: number;
}

export type AppearanceMode = "dark" | "light";

export type StartupPreference = "restore-session" | "new-tab";

export type DownloadBehavior = "ask-where-to-save" | "auto-save";

export type ZoomAction = "in" | "out" | "reset";

export interface UserPreferences {
  version: number;
  searchProvider: SearchProvider;
  appearance: AppearanceMode;
  startup: StartupPreference;
  downloadBehavior: DownloadBehavior;
  downloadDir: string | null;
}

export interface HistoryEntry {
  id: number;
  url: string;
  title: string;
  faviconDataUrl: string | null;
  visitedAtMs: number;
}

export interface PinnedProject {
  id: number;
  label: string;
  url: string;
  pinnedAtMs: number;
}

export interface FindInPageState {
  visible: boolean;
  query: string;
  matchCount: number;
  activeMatch: number;
  failed: boolean;
}

export type FindAction =
  | { kind: "open" }
  | { kind: "search"; query: string }
  | { kind: "next" }
  | { kind: "previous" }
  | { kind: "close" };

export type ActiveOverlay = "sidebar" | "downloads" | "extensions" | "menu";

export type DownloadStatus = "in-progress" | "completed" | "cancelled" | "failed";

export type DetachSide = "left" | "right";

export type TabPageKind = "new-tab" | "web" | "downloads" | "history" | "settings" | "pdf-viewer";

export type ShellPage =
  | { kind: "new-tab" }
  | { kind: "web" }
  | { kind: "downloads" }
  | { kind: "history" }
  | { kind: "settings" }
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

export interface WorkspaceSummary {
  id: string;
  name: string;
  icon: string;
  tabCount: number;
}

export interface QuickSiteRecord {
  origin: string;
  url: string;
  title: string;
  faviconDataUrl: string | null;
  visitCount: number;
  lastVisitedMs: number;
}

export interface BrowserTab {
  id: number;
  title: string;
  url: string;
  pageKind: TabPageKind;
  faviconDataUrl: string | null;
  isLoading: boolean;
  isUnloaded: boolean;
}

export interface ShellSnapshot {
  revision: number;
  toolsVisible: boolean;
  toolsSurfaceVisible: boolean;
  activeTab: number;
  tabs: BrowserTab[];
  canReopenClosedTab: boolean;
  workspaces: WorkspaceSummary[];
  activeWorkspaceId: string | null;
  quickSites: QuickSiteRecord[];
  pinnedProjects: PinnedProject[];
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
  findInPage: FindInPageState;
  activeZoomPercent: number;
  preferences: UserPreferences;
  history: HistoryEntry[];
  downloads: DownloadRecord[];
  hasActiveDownload: boolean;
  aggregateDownloadProgress: number;
  wallpaper: WallpaperState;
  qrDialog: LinkQrDialogState | null;
}

export interface FocusDirective {
  target: string;
}
