export type SearchProvider = "google" | "brave" | "duckduckgo" | "bing";

export interface PlatformInfo {
  os: "linux" | "windows" | "macos";
  arch: string;
  primaryModifier: "Ctrl" | "⌘";
  supportsDockedInspector: boolean;
  supportsNativeGlass: boolean;
}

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

export type BrowserLayout =
  | "nimble-floating"
  | "compact"
  | "utility"
  | "workspace"
  | "centered"
  | "classic";

export type LayoutRestartResponse =
  | { status: "unchanged" }
  | { status: "needs-confirmation"; activeDownloads: number; privateWindows: number }
  | { status: "restarting"; layout: BrowserLayout };

export interface UserPreferences {
  version: number;
  searchProvider: SearchProvider;
  appearance: AppearanceMode;
  browserLayout?: BrowserLayout;
  uiScalePercent?: number;
  startup: StartupPreference;
  downloadBehavior: DownloadBehavior;
  downloadDir: string | null;
  verticalTabs: boolean;
  collapsedVerticalTabs?: boolean;
  glassStyle?: "frosted-glass" | "liquid-glass";
  glassGradientContrast?: number;
  preferDarkSites?: boolean;
  tabHoverPreviews?: boolean;
  tabHoverPreviewMemory?: boolean;
  tabSleepMinutes?: number;
  sleepExclusions?: string[];
  defaultFontFamily?: string;
  defaultFontSize?: number;
  minimumFontSize?: number;
  caretBrowsing?: boolean;
  spellcheckEnabled?: boolean;
  spellcheckLanguages?: string[];
  translateLanguage?: string;
  translateEndpoint?: string;
  customShortcuts?: Record<string, string>;
  confirmCloseMultipleTabs?: boolean;
  onboardingCompleted?: boolean;
  setupGuideSeen?: boolean;
  defaultBrowserPromptDismissed?: boolean;
}

export interface UpdateInfo {
  available: boolean;
  currentVersion: string;
  version: string | null;
  notes: string | null;
}

export interface UpdateProgress {
  phase: "downloading" | "installing";
  downloaded: number;
  total: number | null;
}

export interface UninstallInfo {
  supported: boolean;
  method: string;
  summary: string;
  manualSteps: string[];
}

export interface TranslateTextResult {
  originalText: string;
  translatedText: string;
  detectedSourceLang: string | null;
  targetLang: string;
}

export interface TaskManagerProcessEntry {
  pid: number;
  role: string;
  label: string;
  memoryBytes: number;
  cpuPercent: number;
  threads: number;
}

export interface TaskManagerTabEntry {
  id: number;
  windowLabel: string;
  title: string;
  url: string;
  pageKind: string;
  faviconDataUrl: string | null;
  isActive: boolean;
  isSleeping: boolean;
  isPlayingAudio: boolean;
  isMuted: boolean;
  isPinned: boolean;
  canEndProcess: boolean;
}

export interface TaskManagerSnapshot {
  totalMemoryBytes: number;
  systemMemoryBytes: number;
  totalCpuPercent: number;
  cpuCores: number;
  processes: TaskManagerProcessEntry[];
  tabs: TaskManagerTabEntry[];
}

export interface DefaultBrowserStatus {
  isDefault: boolean;
  currentDefault: string;
  supported: boolean;
}

export interface SpellcheckStatus {
  available: boolean;
  availableLanguages: string[];
}

export interface SavedLoginSummary {
  id: number;
  siteName: string;
  url: string;
  origin: string;
  username: string;
  email: string;
  passwordLen: number;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface PendingSavePasswordPrompt {
  tabId: number;
  siteName: string;
  url: string;
  origin: string;
  username: string;
  email: string;
  password: string;
  isUpdate: boolean;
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
  | { kind: "pdf-results"; tab: number; query: string; count: number }
  | { kind: "open" }
  | { kind: "search"; query: string }
  | { kind: "next" }
  | { kind: "previous" }
  | { kind: "close" };

export type ActiveOverlay = "sidebar" | "site-info" | "shields" | "downloads" | "extensions" | "menu";

export type SitePermissionKind =
  | "camera"
  | "microphone"
  | "location"
  | "notifications"
  | "clipboard-read"
  | "autoplay"
  | "popups";

export type PermissionState = "ask" | "allow" | "block";

export interface SitePermissions {
  camera: PermissionState;
  microphone: PermissionState;
  location: PermissionState;
  notifications: PermissionState;
  clipboardRead: PermissionState;
  autoplay: PermissionState;
  popups: PermissionState;
  updatedAtMs: number;
}

export interface SitePermissionsEntry {
  host: string;
  permissions: SitePermissions;
}

export interface PendingPermissionPrompt {
  id: number;
  tabId: number;
  host: string;
  permissions: SitePermissionKind[];
}

export type PermissionPromptDecision = "allow" | "block" | "dismiss";

export interface TlsCertificateInfo {
  subject: string;
  issuer: string;
  validFrom: string | null;
  validUntil: string | null;
  sanDnsNames: string[];
  sha256Fingerprint: string | null;
  errors: string[];
  chain: string[];
}

export interface SiteCookieInfo {
  name: string;
  domain: string;
  path: string;
  secure: boolean;
  httpOnly: boolean;
  sameSite: string;
  isSession: boolean;
  expiresAtMs: number | null;
}

export interface SiteInfoSnapshot {
  url: string;
  host: string | null;
  origin: string | null;
  security: ConnectionSecurity;
  errorSummary: string | null;
  certificate: TlsCertificateInfo | null;
  cookies: SiteCookieInfo[];
  storageBytes: number;
  storageTypes: string[];
  permissions: SitePermissions;
  requestedPermissions?: SitePermissionKind[];
  hasCustomPermissions: boolean;
  privateMode: boolean;
}

export type BrowsingDataTimeRange =
  | "last-hour"
  | "last-24-hours"
  | "last-7-days"
  | "last-30-days"
  | "all-time";

export interface DeleteBrowsingDataRequest {
  timeRange: BrowsingDataTimeRange;
  history: boolean;
  cookiesAndSiteData: boolean;
  cachedImagesAndFiles: boolean;
  downloadHistory: boolean;
  sitePermissions: boolean;
  wallpaperCache: boolean;
}

export interface BrowsingDataSummary {
  timeRange: BrowsingDataTimeRange;
  historyCount: number;
  cookieSiteCount: number;
  cacheBytes: number;
  downloadCount: number;
  permissionSiteCount: number;
  wallpaperUploadCount: number;
  privateMode: boolean;
}

export interface DeleteBrowsingDataResult {
  clearedHistory: number;
  clearedDownloads: number;
  clearedPermissions: number;
  clearedWallpapers: number;
  clearedCookies: boolean;
  clearedCache: boolean;
}

export type BlockingLevel = "off" | "standard" | "strict";

export interface SiteShieldsConfig {
  enabled: boolean;
  level: BlockingLevel;
  httpsUpgrade: boolean;
  blockScripts: boolean;
  blockThirdPartyCookies: boolean;
}

export interface SiteShieldsPatch {
  enabled?: boolean;
  level?: BlockingLevel;
  httpsUpgrade?: boolean;
  blockScripts?: boolean;
  blockThirdPartyCookies?: boolean;
}

export interface FilterListEntry {
  id: string;
  title: string;
  description: string;
  enabled: boolean;
  strictAuto: boolean;
  ruleCount: number;
}

export interface ShieldsSnapshot {
  host: string | null;
  effective: SiteShieldsConfig;
  defaults: SiteShieldsConfig;
  hasSiteOverride: boolean;
  blockedCount: number;
  blockedDomains: string[];
  totalBlocked: number;
  customRules: string;
  customRuleCount: number;
  filterLists?: FilterListEntry[];
  activeRuleCount?: number;
  autoUpdateLists?: boolean;
  lastListsUpdateMs?: number | null;
}

export type DownloadStatus = "in-progress" | "completed" | "cancelled" | "failed";

export type DetachSide = "left" | "right";

export type TabPageKind =
  | "new-tab"
  | "web"
  | "downloads"
  | "history"
  | "settings"
  | "privacy-policy"
  | "legal-terms"
  | "pdf-viewer";

export type ShellPage =
  | { kind: "new-tab" }
  | { kind: "web" }
  | { kind: "downloads" }
  | { kind: "history" }
  | { kind: "settings" }
  | { kind: "privacy-policy" }
  | { kind: "legal-terms" }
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
  isDangerous?: boolean;
  dangerReason?: string | null;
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
  pinned: boolean;
  muted: boolean;
  siteMuted: boolean;
  committedUrl: string | null;
}

export interface TabHoverPreviewData {
  tabId: number;
  thumbnailDataUrl: string | null;
  memoryBytes: number | null;
  memorySharedTabs: number;
  memoryIsEstimated: boolean;
  isSleeping: boolean;
  isPlayingAudio: boolean;
}

export interface ClosedTabSummary {
  title: string;
  url: string;
  pageKind: TabPageKind;
  faviconDataUrl: string | null;
  closedAtMs: number;
}

export interface CloseWindowPrompt {
  tabCount: number;
  activeDownloads: number;
  isPrivate: boolean;
  restoresSession: boolean;
  canDisablePrompt: boolean;
}

export interface ShellSnapshot {
  privateMode?: boolean;
  appMode?: boolean;
  browserLayout?: BrowserLayout;
  fullscreen?: boolean;
  blockThirdPartyCookies?: boolean;
  revision: number;
  toolsVisible: boolean;
  toolsSurfaceVisible: boolean;
  activeTab: number;
  tabs: BrowserTab[];
  canReopenClosedTab: boolean;
  closedTabs?: ClosedTabSummary[];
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
  splitView: { left: number; right: number; ratio: number } | null;
  inspector: InspectorSnapshot | null;
  shields?: ShieldsSnapshot;
  sitePermissions?: SitePermissionsEntry[];
  permissionPrompt?: PendingPermissionPrompt | null;
  savePasswordPrompt?: PendingSavePasswordPrompt | null;
  closeWindowPrompt?: CloseWindowPrompt | null;
  hasSavedLoginForActiveSite?: boolean;
  bannerHeight?: number;
}

export interface ResponsiveViewport {
  width: number;
  height: number;
}

export interface InspectorSnapshot {
  tabId: number;
  docked: boolean;
  dockRect: LogicalRect | null;
  dividerRect: LogicalRect | null;
  controlsRect: LogicalRect | null;
  responsive: ResponsiveViewport | null;
  scrollable: boolean;
}

export type InspectorAction =
  | { kind: "toggle" | "close" | "toggle-responsive" | "rotate" }
  | { kind: "resize-dock"; width: number }
  | ({ kind: "set-viewport" } & ResponsiveViewport);

export interface FocusDirective {
  target: string;
}


export type TabAction =
  | { kind: "new" | "next" | "prev" | "reopen-closed" | "toggle-vertical" | "toggle-collapsed-tabs" | "focus-address" }
  | { kind: "reopen-closed-at"; index: number }
  | { kind: "select" | "close" | "new-after" | "move-to-new-window" | "duplicate"
    | "toggle-pin" | "toggle-mute-tab" | "toggle-mute-site" | "close-duplicates"
    | "close-others" | "separate-split"; id: number }
  | { kind: "split"; id: number; partner: number | null }
  | { kind: "resize-split"; ratio: number }
  | { kind: "reorder"; id: number; toIndex: number }
  | { kind: "detach"; id: number; side: DetachSide };
