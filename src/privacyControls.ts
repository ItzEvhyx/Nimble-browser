import { invoke } from "@tauri-apps/api/core";
import { isBackdropClick } from "./dialog.ts";
import { formatBytes } from "./overlayCoordinator.ts";
import {
  createPermissionPromptGuard,
  formatPermissionPromptOrigin,
} from "./permissionPromptGuard.ts";
import type {
  BrowsingDataSummary,
  BrowsingDataTimeRange,
  DeleteBrowsingDataRequest,
  DeleteBrowsingDataResult,
  PendingPermissionPrompt,
  PermissionPromptDecision,
  PermissionState,
  ShellSnapshot,
  SiteInfoSnapshot,
  SitePermissionKind,
  SitePermissions,
  SitePermissionsEntry,
} from "./types.ts";

const SAFE_ERROR_NAME_RE = /^(?:[A-Z][A-Za-z]{0,24})?(?:Error|Exception)$/;
const SAFE_ERROR_CODE_RE = /^(?:E[A-Z]{2,15}|ERR_[A-Z0-9_]{1,20})$/;

/**
 * Produces a non-sensitive diagnostic summary of a provider or IPC error without
 * emitting raw error messages, stack traces, URLs, cookies, or credentials.
 */
export function summarizeDiagnosticError(err: unknown): string {
  if (err === null) return "null_error";
  if (err === undefined) return "unknown_error";
  if (typeof err === "string") return "ipc_or_string_error";
  if (typeof err === "number" && Number.isInteger(err) && Math.abs(err) < 100_000) {
    return `code=${err}`;
  }
  if (typeof err !== "object") return `${typeof err}_error`;

  const record = err as { name?: unknown; code?: unknown };
  const parts: string[] = [];

  if (typeof record.name === "string" && SAFE_ERROR_NAME_RE.test(record.name)) {
    parts.push(record.name);
  }
  if (
    typeof record.code === "number" &&
    Number.isInteger(record.code) &&
    Math.abs(record.code) < 100_000
  ) {
    parts.push(`code=${record.code}`);
  } else if (typeof record.code === "string" && SAFE_ERROR_CODE_RE.test(record.code)) {
    parts.push(`code=${record.code}`);
  }

  return parts.length > 0 ? parts.join(", ") : "object_error";
}

export function formatDiagnosticLogMessage(context: string, err: unknown): string {
  return `[Nimble] ${context} (${summarizeDiagnosticError(err)})`;
}

export function logDiagnosticWarn(context: string, err: unknown): void {
  console.warn(formatDiagnosticLogMessage(context, err));
}

export function logDiagnosticError(context: string, err: unknown): void {
  console.error(formatDiagnosticLogMessage(context, err));
}

export interface PrivacyControlsOptions {
  state: () => ShellSnapshot | null;
  render: (next: ShellSnapshot) => void;
  isEditingAddress: () => boolean;
  syncInput: (force?: boolean) => void;
  alignBackdrop: () => void;
  restoreContentFocus: () => void;
  onDismissPopup: () => void;
  onBeforeOpenModal: () => void;
}

const PERMISSION_LABELS: Record<SitePermissionKind, string> = {
  camera: "camera",
  microphone: "microphone",
  location: "location",
  notifications: "notifications",
  "clipboard-read": "clipboard",
  autoplay: "autoplay",
  popups: "popups",
};

function readSitePermissionState(
  permissions: SitePermissions,
  kind: SitePermissionKind,
): PermissionState {
  switch (kind) {
    case "camera":
      return permissions.camera;
    case "microphone":
      return permissions.microphone;
    case "location":
      return permissions.location;
    case "notifications":
      return permissions.notifications;
    case "clipboard-read":
      return permissions.clipboardRead;
    case "autoplay":
      return permissions.autoplay;
    case "popups":
      return permissions.popups;
  }
}

export function formatPermissionPromptCopy(permissions: readonly SitePermissionKind[]): string {
  const labels = permissions.map((p) => PERMISSION_LABELS[p] ?? p);
  if (labels.length === 0) return "requests a site permission";
  if (labels.length === 1) {
    if (permissions[0] === "clipboard-read") return "wants to read your clipboard";
    return `wants to use ${labels[0]}`;
  }
  if (labels.length === 2) return `wants to use ${labels[0]} and ${labels[1]}`;
  return `wants to use ${labels.slice(0, -1).join(", ")}, and ${labels[labels.length - 1]}`;
}

export function describeCustomPermissionsSummary(entry: SitePermissionsEntry): string {
  const p = entry.permissions;
  const parts: string[] = [];
  const add = (label: string, state: PermissionState) => {
    if (state === "allow") parts.push(`${label}: Allow`);
    else if (state === "block") parts.push(`${label}: Block`);
  };
  add("Camera", p.camera);
  add("Mic", p.microphone);
  add("Location", p.location);
  add("Notifications", p.notifications);
  add("Clipboard", p.clipboardRead);
  add("Autoplay", p.autoplay);
  add("Popups", p.popups);
  return parts.join(" · ");
}

export function createPrivacyControls(options: PrivacyControlsOptions) {
  // Omnibox Site Info trigger + popup elements
  const siteInfoBtn = document.getElementById("btn-site-info") as HTMLButtonElement;
  const addressSearchIcon = document.getElementById("icon-search") as HTMLImageElement;
  const viewSiteInfo = document.getElementById("view-site-info") as HTMLElement;
  const closeSiteInfoBtn = document.getElementById("btn-close-site-info") as HTMLButtonElement;
  const siteInfoHostEl = document.getElementById("site-info-host") as HTMLElement;
  const siteInfoSecuritySubEl = document.getElementById("site-info-security-sub") as HTMLElement;
  const siteInfoCertDetails = document.getElementById("site-info-cert-details") as HTMLDetailsElement;
  const siteInfoConnDot = document.getElementById("site-info-conn-dot") as HTMLElement;
  const siteInfoConnTitle = document.getElementById("site-info-conn-title") as HTMLElement;
  const siteInfoConnDesc = document.getElementById("site-info-conn-desc") as HTMLElement;
  const siteInfoCertEmpty = document.getElementById("site-info-cert-empty") as HTMLElement;
  const siteInfoCertGrid = document.getElementById("site-info-cert-grid") as HTMLElement;
  const certSubjectEl = document.getElementById("cert-subject") as HTMLElement;
  const certIssuerEl = document.getElementById("cert-issuer") as HTMLElement;
  const certValidFromEl = document.getElementById("cert-valid-from") as HTMLElement;
  const certValidUntilEl = document.getElementById("cert-valid-until") as HTMLElement;
  const certSansRow = document.getElementById("cert-sans-row") as HTMLElement;
  const certSansEl = document.getElementById("cert-sans") as HTMLElement;
  const certFpRow = document.getElementById("cert-fp-row") as HTMLElement;
  const certFpEl = document.getElementById("cert-fingerprint") as HTMLElement;
  const certChainRow = document.getElementById("cert-chain-row") as HTMLElement;
  const certChainEl = document.getElementById("cert-chain") as HTMLElement;
  const certErrorsList = document.getElementById("site-info-cert-errors") as HTMLUListElement;

  const siteInfoStorageSummary = document.getElementById("site-info-storage-summary") as HTMLElement;
  const siteInfoStorageTags = document.getElementById("site-info-storage-tags") as HTMLElement;
  const siteInfoCookieList = document.getElementById("site-info-cookie-list") as HTMLUListElement;
  const siteInfoCookieEmpty = document.getElementById("site-info-cookie-empty") as HTMLElement;
  const clearSiteDataBtn = document.getElementById("btn-clear-site-data") as HTMLButtonElement;
  const toggleAllSitePermsBtn = document.getElementById(
    "btn-toggle-all-site-perms",
  ) as HTMLButtonElement;
  const resetSitePermsBtn = document.getElementById("btn-reset-site-perms") as HTMLButtonElement;
  const siteInfoPermissionsSection = document.getElementById(
    "site-info-permissions-section",
  ) as HTMLElement;
  const siteInfoPermList = document.getElementById("site-info-perm-list") as HTMLElement;
  const siteInfoPermEmpty = document.getElementById("site-info-perm-empty") as HTMLElement;
  const siteInfoReloadBanner = document.getElementById("site-info-reload-banner") as HTMLElement;
  const siteInfoReloadCopy = document.getElementById("site-info-reload-copy") as HTMLElement;
  const siteInfoReloadBtn = document.getElementById("btn-site-info-reload") as HTMLButtonElement;

  // Live permission prompt banner
  const permissionPromptEl = document.getElementById("permission-prompt") as HTMLElement;
  const permissionPromptTitle = document.getElementById("permission-prompt-title") as HTMLElement;
  const permissionPromptCopy = document.getElementById("permission-prompt-copy") as HTMLElement;
  const permAllowBtn = document.getElementById("btn-perm-allow") as HTMLButtonElement;
  const permBlockBtn = document.getElementById("btn-perm-block") as HTMLButtonElement;
  const permDismissBtn = document.getElementById("btn-perm-dismiss") as HTMLButtonElement;

  // Settings Privacy & Site Permissions card
  const settingsDeleteDataBtn = document.getElementById(
    "btn-settings-delete-data",
  ) as HTMLButtonElement;
  const settingsPermsCount = document.getElementById("settings-permissions-count") as HTMLElement;
  const settingsPermsList = document.getElementById("settings-permissions-list") as HTMLUListElement;
  const settingsPermsEmpty = document.getElementById("settings-permissions-empty") as HTMLElement;

  // Granular Delete Browsing Data modal
  const deleteDataDialog = document.getElementById("delete-data-dialog") as HTMLDialogElement;
  const closeDeleteDataBtn = document.getElementById("btn-close-delete-data") as HTMLButtonElement;
  const cancelDeleteDataBtn = document.getElementById("btn-cancel-delete-data") as HTMLButtonElement;
  const confirmDeleteDataBtn = document.getElementById(
    "btn-confirm-delete-data",
  ) as HTMLButtonElement;
  const deleteDataPrivateNote = document.getElementById("delete-data-private-note") as HTMLElement;
  const deleteDataRangeSelect = document.getElementById("delete-data-range") as HTMLSelectElement;
  const deleteOptHistoryRow = document.getElementById("delete-opt-history-row") as HTMLElement;
  const deleteOptWallpapersRow = document.getElementById("delete-opt-wallpapers-row") as HTMLElement;
  const chkDeleteHistory = document.getElementById("chk-delete-history") as HTMLInputElement;
  const chkDeleteCookies = document.getElementById("chk-delete-cookies") as HTMLInputElement;
  const chkDeleteCache = document.getElementById("chk-delete-cache") as HTMLInputElement;
  const chkDeleteDownloads = document.getElementById("chk-delete-downloads") as HTMLInputElement;
  const chkDeletePermissions = document.getElementById("chk-delete-permissions") as HTMLInputElement;
  const chkDeleteWallpapers = document.getElementById("chk-delete-wallpapers") as HTMLInputElement;
  const deleteMetaHistory = document.getElementById("delete-meta-history") as HTMLElement;
  const deleteMetaCookies = document.getElementById("delete-meta-cookies") as HTMLElement;
  const deleteMetaCache = document.getElementById("delete-meta-cache") as HTMLElement;
  const deleteMetaDownloads = document.getElementById("delete-meta-downloads") as HTMLElement;
  const deleteMetaPermissions = document.getElementById("delete-meta-permissions") as HTMLElement;
  const deleteMetaWallpapers = document.getElementById("delete-meta-wallpapers") as HTMLElement;
  const deleteDataStatus = document.getElementById("delete-data-status") as HTMLElement;

  let currentSiteInfo: SiteInfoSnapshot | null = null;
  let lastSiteInfoOrigin: string | null = null;
  let showAllSitePerms = false;
  const sessionTouchedPerms = new Set<SitePermissionKind>();
  let siteInfoFetchSeq = 0;
  let activePromptId: number | null = null;
  const promptGuard = createPermissionPromptGuard();
  let promptArmTimer: number | null = null;
  let deleteSummarySeq = 0;
  let deleteBusy = false;
  let lastSettingsPermsKey = "";

  function isDeleteDataOpen(): boolean {
    return deleteDataDialog.open;
  }

  function renderSiteInfoTrigger(state: ShellSnapshot): void {
    const isWeb = state.activePage.kind === "web" && Boolean(state.navigation.url);
    const editing = options.isEditingAddress();
    // Always keep the Site Settings trigger visible on web pages even while
    // focusing/editing the address bar so users can open it in one click.
    siteInfoBtn.hidden = !isWeb;
    addressSearchIcon.hidden = isWeb && !editing;
    if (!isWeb) return;

    const sec = state.navigation.security;
    siteInfoBtn.dataset.security = sec;
    siteInfoBtn.setAttribute("aria-expanded", String(state.activeOverlay === "site-info"));
    siteInfoBtn.classList.toggle("is-active", state.activeOverlay === "site-info");

    switch (sec) {
      case "secure":
        siteInfoBtn.title = "Connection is secure · View site information";
        break;
      case "local":
        siteInfoBtn.title = "Local address · View site information";
        break;
      case "insecure":
        siteInfoBtn.title = "Not secure (HTTP) · View site information";
        break;
      case "tls-error":
        siteInfoBtn.title = "Certificate error · View details";
        break;
      case "load-error":
        siteInfoBtn.title = "Page load error · View site information";
        break;
      default:
        siteInfoBtn.title = "View site information";
        break;
    }
  }

  function renderSiteInfoSnapshot(info: SiteInfoSnapshot, showReloadHint?: string): void {
    currentSiteInfo = info;
    const hasHost = Boolean(info.host);

    siteInfoHostEl.textContent = info.origin ?? info.host ?? "Internal page";
    siteInfoConnDot.dataset.state = info.security;

    switch (info.security) {
      case "secure":
        siteInfoSecuritySubEl.textContent = info.privateMode
          ? "Secure HTTPS · Private session"
          : "Secure HTTPS connection";
        siteInfoConnTitle.textContent = "Connection is secure";
        siteInfoConnDesc.textContent = info.certificate
          ? `Verified by ${info.certificate.issuer}`
          : "Encrypted with HTTPS";
        break;
      case "local":
        siteInfoSecuritySubEl.textContent = "Local loopback address";
        siteInfoConnTitle.textContent = "Local development site";
        siteInfoConnDesc.textContent = info.origin ?? info.url;
        break;
      case "insecure":
        siteInfoSecuritySubEl.textContent = "Unencrypted HTTP connection";
        siteInfoConnTitle.textContent = "Connection is not secure";
        siteInfoConnDesc.textContent = "Data sent on this page is not encrypted";
        break;
      case "tls-error":
        siteInfoSecuritySubEl.textContent = "TLS certificate validation failed";
        siteInfoConnTitle.textContent = "Certificate is not valid";
        siteInfoConnDesc.textContent = info.errorSummary ?? "Untrusted or expired certificate";
        siteInfoCertDetails.open = true;
        break;
      case "load-error":
        siteInfoSecuritySubEl.textContent = "Unable to load page";
        siteInfoConnTitle.textContent = "Page failed to load";
        siteInfoConnDesc.textContent = info.errorSummary ?? "Connection interrupted";
        break;
      default:
        siteInfoSecuritySubEl.textContent = "Internal Nimble page";
        siteInfoConnTitle.textContent = "Internal page";
        siteInfoConnDesc.textContent = "Managed locally by Nimble";
        break;
    }

    const cert = info.certificate;
    if (cert) {
      siteInfoCertEmpty.hidden = true;
      siteInfoCertGrid.hidden = false;
      certSubjectEl.textContent = cert.subject;
      certIssuerEl.textContent = cert.issuer;
      certValidFromEl.textContent = cert.validFrom ?? "—";
      certValidUntilEl.textContent = cert.validUntil ?? "—";

      if (cert.sanDnsNames.length > 0) {
        certSansRow.hidden = false;
        certSansEl.textContent = cert.sanDnsNames.join(", ");
      } else {
        certSansRow.hidden = true;
      }

      if (cert.sha256Fingerprint) {
        certFpRow.hidden = false;
        certFpEl.textContent = cert.sha256Fingerprint;
      } else {
        certFpRow.hidden = true;
      }

      if (cert.chain.length > 1) {
        certChainRow.hidden = false;
        certChainEl.textContent = cert.chain.join(" → ");
      } else {
        certChainRow.hidden = true;
      }

      if (cert.errors.length > 0) {
        certErrorsList.hidden = false;
        certErrorsList.replaceChildren(
          ...cert.errors.map((err) => {
            const li = document.createElement("li");
            li.textContent = err;
            return li;
          }),
        );
      } else {
        certErrorsList.hidden = true;
        certErrorsList.replaceChildren();
      }
    } else {
      siteInfoCertEmpty.hidden = false;
      siteInfoCertEmpty.textContent =
        info.security === "insecure"
          ? "Plain HTTP connections do not use a TLS certificate."
          : info.security === "local"
            ? "Localhost development server (no public TLS certificate)."
            : "No TLS certificate details available for this page.";
      siteInfoCertGrid.hidden = true;
      certErrorsList.hidden = true;
      certErrorsList.replaceChildren();
    }

    // Cookies & site data
    const cookieCount = info.cookies.length;
    const cookieLabel = cookieCount === 1 ? "1 cookie" : `${cookieCount} cookies`;
    const storageLabel = info.storageBytes > 0 ? ` · ${formatBytes(info.storageBytes)}` : "";
    siteInfoStorageSummary.textContent = hasHost
      ? `${cookieLabel}${storageLabel}`
      : "Not applicable";

    if (info.storageTypes.length > 0) {
      siteInfoStorageTags.hidden = false;
      siteInfoStorageTags.replaceChildren(
        ...info.storageTypes.map((label) => {
          const span = document.createElement("span");
          span.className = "site-info-storage-tag";
          span.textContent = label;
          return span;
        }),
      );
    } else {
      siteInfoStorageTags.hidden = true;
      siteInfoStorageTags.replaceChildren();
    }

    if (info.cookies.length > 0) {
      siteInfoCookieList.hidden = false;
      siteInfoCookieEmpty.hidden = true;
      siteInfoCookieList.replaceChildren(
        ...info.cookies.map((cookie) => {
          const li = document.createElement("li");
          li.className = "site-info-cookie-item";

          const meta = document.createElement("div");
          meta.className = "site-info-cookie-meta";

          const name = document.createElement("span");
          name.className = "site-info-cookie-name";
          name.textContent = cookie.name;
          name.title = `${cookie.name} (${cookie.domain}${cookie.path})`;

          const flags: string[] = [cookie.domain];
          if (cookie.isSession) {
            flags.push("Session");
          } else if (cookie.expiresAtMs) {
            flags.push(`Exp ${new Date(cookie.expiresAtMs).toLocaleDateString()}`);
          }
          if (cookie.secure) flags.push("Secure");
          if (cookie.httpOnly) flags.push("HttpOnly");

          const sub = document.createElement("span");
          sub.className = "site-info-cookie-sub";
          sub.textContent = flags.join(" · ");

          meta.append(name, sub);

          const delBtn = document.createElement("button");
          delBtn.type = "button";
          delBtn.className = "site-info-cookie-del";
          delBtn.textContent = "×";
          delBtn.title = `Remove cookie ${cookie.name}`;
          delBtn.setAttribute("aria-label", `Remove cookie ${cookie.name}`);
          delBtn.addEventListener("click", async () => {
            delBtn.disabled = true;
            try {
              const updated = await invoke<SiteInfoSnapshot>("delete_site_cookie", {
                url: info.url,
                name: cookie.name,
                domain: cookie.domain,
                path: cookie.path,
              });
              renderSiteInfoSnapshot(updated, "Cookie removed · reload to refresh page");
            } catch (err) {
              logDiagnosticWarn("delete_site_cookie failed", err);
              delBtn.disabled = false;
            }
          });

          li.append(meta, delBtn);
          return li;
        }),
      );
    } else {
      siteInfoCookieList.hidden = true;
      siteInfoCookieList.replaceChildren();
      siteInfoCookieEmpty.hidden = false;
    }

    clearSiteDataBtn.disabled = !hasHost || (info.cookies.length === 0 && info.storageBytes === 0 && info.storageTypes.length === 0);

    // Site permissions — show only enabled/customized or requested permissions by default,
    // with an optional toggle to reveal all permissions when the user wants to pre-configure one.
    if (info.origin !== lastSiteInfoOrigin) {
      lastSiteInfoOrigin = info.origin;
      showAllSitePerms = false;
      sessionTouchedPerms.clear();
    }
    siteInfoPermissionsSection.classList.toggle("is-disabled", !hasHost);
    resetSitePermsBtn.hidden = !hasHost || !info.hasCustomPermissions;

    const requestedSet = new Set<SitePermissionKind>(info.requestedPermissions ?? []);
    const permRows = Array.from(
      viewSiteInfo.querySelectorAll<HTMLElement>(".site-info-perm-row[data-perm]"),
    );
    let relevantCount = 0;
    let visibleCount = 0;
    for (const row of permRows) {
      const kind = row.dataset.perm as SitePermissionKind;
      const current = readSitePermissionState(info.permissions, kind);
      const isRelevant =
        hasHost &&
        (current !== "ask" || requestedSet.has(kind) || sessionTouchedPerms.has(kind));
      if (isRelevant) relevantCount += 1;
      const shouldShow = hasHost && (showAllSitePerms || isRelevant);
      row.hidden = !shouldShow;
      if (shouldShow) visibleCount += 1;
    }

    siteInfoPermList.hidden = visibleCount === 0;
    siteInfoPermEmpty.hidden = visibleCount > 0;
    siteInfoPermEmpty.textContent = hasHost
      ? "No active permissions for this site."
      : "Open a website to manage site permissions.";

    const hasHiddenPerms = hasHost && relevantCount < permRows.length;
    toggleAllSitePermsBtn.hidden = !hasHiddenPerms;
    toggleAllSitePermsBtn.textContent = showAllSitePerms ? "Active only" : "Show all";
    toggleAllSitePermsBtn.setAttribute("aria-expanded", String(showAllSitePerms));

    for (const btn of viewSiteInfo.querySelectorAll<HTMLButtonElement>("[data-perm-kind]")) {
      const kind = btn.dataset.permKind as SitePermissionKind;
      const btnState = btn.dataset.permState as PermissionState;
      const current = readSitePermissionState(info.permissions, kind);
      btn.setAttribute("aria-checked", String(current === btnState));
      btn.disabled = !hasHost;
    }

    if (showReloadHint) {
      siteInfoReloadCopy.textContent = showReloadHint;
      siteInfoReloadBanner.hidden = false;
    } else {
      siteInfoReloadBanner.hidden = true;
    }

    // Re-sync the Linux overlay input region whenever Site Info content expands
    // or collapses (e.g., Show all, Reset all, or reload banner appearing).
    options.alignBackdrop();
    options.syncInput(true);
    window.requestAnimationFrame(() => {
      options.alignBackdrop();
      options.syncInput(true);
    });
  }

  async function refreshSiteInfo(): Promise<void> {
    const seq = ++siteInfoFetchSeq;
    showAllSitePerms = false;
    sessionTouchedPerms.clear();
    try {
      const info = await invoke<SiteInfoSnapshot>("get_site_info");
      if (seq !== siteInfoFetchSeq) return;
      renderSiteInfoSnapshot(info);
    } catch (err) {
      logDiagnosticWarn("get_site_info failed", err);
    }
  }

  function isPermissionPromptOccluded(): boolean {
    const state = options.state();
    if (permissionPromptEl.hidden || !permissionPromptTitle.textContent ||
        !state || state.permissionPrompt?.id !== activePromptId || state.activeOverlay ||
        state.qrDialog || state.closeWindowPrompt || state.savePasswordPrompt ||
        document.querySelector("dialog[open]")) return true;
    // Check the origin, request and both controls, including after layout changes.
    return [permissionPromptTitle, permissionPromptCopy, permAllowBtn, permBlockBtn].some((el) => {
      const rect = el.getBoundingClientRect();
      if (!rect.width || !rect.height || rect.top < 0 || rect.left < 0 ||
          rect.bottom > window.innerHeight || rect.right > window.innerWidth) return true;
      return [0.1, 0.5, 0.9].some((fraction) => !el.contains(
        document.elementFromPoint(rect.left + rect.width * fraction, rect.top + rect.height / 2),
      ));
    });
  }

  function clearPromptArmTimer(): void {
    if (promptArmTimer !== null) {
      window.clearTimeout(promptArmTimer);
      promptArmTimer = null;
    }
  }

  function syncPermissionPromptInteractivity(): void {
    clearPromptArmTimer();
    if (activePromptId === null || permissionPromptEl.hidden) {
      permAllowBtn.disabled = false;
      permBlockBtn.disabled = false;
      permAllowBtn.removeAttribute("aria-disabled");
      permBlockBtn.removeAttribute("aria-disabled");
      return;
    }
    const now = performance.now();
    const remaining = promptGuard.onEnvironmentChange(
      {
        windowFocused: document.hasFocus(),
        documentVisible: document.visibilityState !== "hidden",
        occluded: isPermissionPromptOccluded(),
      },
      now,
    );
    const blocked = remaining > 0;
    permAllowBtn.disabled = blocked;
    permBlockBtn.disabled = blocked;
    if (blocked) {
      permAllowBtn.setAttribute("aria-disabled", "true");
      permBlockBtn.setAttribute("aria-disabled", "true");
    } else {
      permAllowBtn.removeAttribute("aria-disabled");
      permBlockBtn.removeAttribute("aria-disabled");
    }
    // Animating overlays can cover or uncover the prompt without focus events.
    // Watch only while a permission request is actually displayed.
    promptArmTimer = window.setTimeout(syncPermissionPromptInteractivity, 100);
  }

  function renderPermissionPrompt(prompt: PendingPermissionPrompt | null): boolean {
    const wasVisible = !permissionPromptEl.hidden;
    if (!prompt) {
      activePromptId = null;
      promptGuard.onPromptShown(null, performance.now());
      clearPromptArmTimer();
      permissionPromptEl.hidden = true;
      return wasVisible;
    }
    activePromptId = prompt.id;
    permissionPromptTitle.textContent = formatPermissionPromptOrigin(prompt.host);
    permissionPromptCopy.textContent = formatPermissionPromptCopy(prompt.permissions);
    permissionPromptEl.hidden = false;
    promptGuard.onPromptShown(prompt.id, performance.now());
    syncPermissionPromptInteractivity();
    return !wasVisible;
  }

  async function resolvePermissionPrompt(
    decision: PermissionPromptDecision,
    event?: MouseEvent,
  ): Promise<void> {
    if (activePromptId === null) return;
    const now = performance.now();
    promptGuard.onEnvironmentChange(
      {
        windowFocused: document.hasFocus(),
        documentVisible: document.visibilityState !== "hidden",
        occluded: isPermissionPromptOccluded(),
      },
      now,
    );
    if (!promptGuard.canAcceptDecision(decision, now, { isTrusted: event?.isTrusted })) {
      syncPermissionPromptInteractivity();
      return;
    }
    const id = activePromptId;
    activePromptId = null;
    promptGuard.onPromptShown(null, now);
    clearPromptArmTimer();
    try {
      const next = await invoke<ShellSnapshot>("respond_permission_prompt", { id, decision });
      options.render(next);
      if (next.activePopup === "site-info") {
        void refreshSiteInfo();
      }
    } catch (err) {
      logDiagnosticWarn("respond_permission_prompt failed", err);
    }
  }

  function renderSettingsPrivacy(entries: readonly SitePermissionsEntry[] | undefined): void {
    const list = entries ?? [];
    const key = JSON.stringify(list);
    if (key === lastSettingsPermsKey) return;
    lastSettingsPermsKey = key;

    settingsPermsCount.textContent = list.length === 1 ? "1 site" : `${list.length} sites`;
    if (list.length === 0) {
      settingsPermsList.hidden = true;
      settingsPermsList.replaceChildren();
      settingsPermsEmpty.hidden = false;
      return;
    }

    settingsPermsEmpty.hidden = true;
    settingsPermsList.hidden = false;
    settingsPermsList.replaceChildren(
      ...list.map((entry) => {
        const li = document.createElement("li");
        li.className = "settings-permissions-item";

        const meta = document.createElement("div");
        meta.className = "settings-permissions-item-meta";
        const hostEl = document.createElement("strong");
        hostEl.textContent = entry.host;
        const summaryEl = document.createElement("span");
        summaryEl.textContent = describeCustomPermissionsSummary(entry);
        meta.append(hostEl, summaryEl);

        const resetBtn = document.createElement("button");
        resetBtn.type = "button";
        resetBtn.className = "settings-dir-btn is-subtle";
        resetBtn.textContent = "Reset";
        resetBtn.addEventListener("click", async () => {
          resetBtn.disabled = true;
          try {
            await invoke("reset_site_permissions", { host: entry.host });
          } catch (err) {
            logDiagnosticWarn("reset_site_permissions failed", err);
            resetBtn.disabled = false;
          }
        });

        li.append(meta, resetBtn);
        return li;
      }),
    );
  }

  function updateDeleteConfirmState(): void {
    const anyChecked =
      (!deleteOptHistoryRow.hidden && chkDeleteHistory.checked) ||
      chkDeleteCookies.checked ||
      chkDeleteCache.checked ||
      chkDeleteDownloads.checked ||
      chkDeletePermissions.checked ||
      (!deleteOptWallpapersRow.hidden && chkDeleteWallpapers.checked);
    confirmDeleteDataBtn.disabled = deleteBusy || !anyChecked;
  }

  async function refreshBrowsingDataSummary(): Promise<void> {
    const seq = ++deleteSummarySeq;
    const timeRange = deleteDataRangeSelect.value as BrowsingDataTimeRange;
    try {
      const summary = await invoke<BrowsingDataSummary>("get_browsing_data_summary", { timeRange });
      if (seq !== deleteSummarySeq) return;

      deleteDataPrivateNote.hidden = !summary.privateMode;
      deleteOptHistoryRow.hidden = summary.privateMode;
      deleteOptWallpapersRow.hidden = summary.privateMode;

      deleteMetaHistory.textContent =
        summary.historyCount === 1
          ? "1 visited page · also clears matching Quick sites"
          : `${summary.historyCount.toLocaleString()} visited pages · also clears matching Quick sites`;
      deleteMetaCookies.textContent =
        summary.cookieSiteCount > 0
          ? `${summary.cookieSiteCount.toLocaleString()} ${summary.cookieSiteCount === 1 ? "site" : "sites"} · signs you out of most websites`
          : "Signs you out of most websites";
      deleteMetaCache.textContent =
        summary.cacheBytes > 0
          ? `${formatBytes(summary.cacheBytes)} cached · frees disk and memory cache`
          : "Frees disk and memory cache";
      deleteMetaDownloads.textContent =
        summary.downloadCount === 1
          ? "1 download entry · keeps files on disk"
          : `${summary.downloadCount.toLocaleString()} download entries · keeps files on disk`;
      deleteMetaPermissions.textContent =
        summary.permissionSiteCount === 1
          ? "1 site with custom permissions"
          : `${summary.permissionSiteCount.toLocaleString()} sites with custom permissions`;
      deleteMetaWallpapers.textContent =
        summary.wallpaperUploadCount === 1
          ? "1 uploaded custom wallpaper"
          : `${summary.wallpaperUploadCount.toLocaleString()} uploaded custom wallpapers`;
      updateDeleteConfirmState();
    } catch (err) {
      logDiagnosticWarn("get_browsing_data_summary failed", err);
    }
  }

  function openDeleteDataDialog(preset?: { historyOnly?: boolean }): void {
    options.onBeforeOpenModal();
    const privateMode = Boolean(options.state()?.privateMode);
    deleteDataPrivateNote.hidden = !privateMode;
    deleteOptHistoryRow.hidden = privateMode;
    deleteOptWallpapersRow.hidden = privateMode;

    if (preset?.historyOnly && !privateMode) {
      chkDeleteHistory.checked = true;
      chkDeleteCookies.checked = false;
      chkDeleteCache.checked = false;
      chkDeleteDownloads.checked = false;
      chkDeletePermissions.checked = false;
      chkDeleteWallpapers.checked = false;
    } else {
      chkDeleteHistory.checked = !privateMode;
      chkDeleteCookies.checked = true;
      chkDeleteCache.checked = true;
      chkDeleteDownloads.checked = false;
      chkDeletePermissions.checked = false;
      chkDeleteWallpapers.checked = false;
    }

    deleteDataStatus.hidden = true;
    deleteDataStatus.textContent = "";
    deleteBusy = false;
    confirmDeleteDataBtn.textContent = "Delete data";
    updateDeleteConfirmState();

    if (!deleteDataDialog.open) {
      deleteDataDialog.showModal();
    }
    options.syncInput(true);
    void refreshBrowsingDataSummary();
  }

  function closeDeleteDataDialog(): void {
    if (!deleteDataDialog.open) return;
    deleteDataDialog.close();
  }

  // Wire up Site Info events
  closeSiteInfoBtn.addEventListener("click", () => options.onDismissPopup());

  toggleAllSitePermsBtn.addEventListener("click", () => {
    if (!currentSiteInfo) return;
    showAllSitePerms = !showAllSitePerms;
    renderSiteInfoSnapshot(currentSiteInfo);
  });

  for (const btn of viewSiteInfo.querySelectorAll<HTMLButtonElement>("[data-perm-kind]")) {
    btn.addEventListener("click", async () => {
      const originKey = currentSiteInfo?.origin;
      if (!originKey) return;
      const permission = btn.dataset.permKind as SitePermissionKind;
      const permissionState = btn.dataset.permState as PermissionState;
      sessionTouchedPerms.add(permission);
      try {
        const updated = await invoke<SiteInfoSnapshot>("update_site_permission", {
          host: originKey,
          permission,
          permissionState,
        });
        renderSiteInfoSnapshot(
          updated,
          permission === "autoplay"
            ? "Reload page to apply autoplay policy"
            : permission === "popups"
              ? undefined
              : "Reload page to apply permission changes",
        );
      } catch (err) {
        logDiagnosticWarn("update_site_permission failed", err);
      }
    });
  }

  resetSitePermsBtn.addEventListener("click", async () => {
    const originKey = currentSiteInfo?.origin;
    if (!originKey) return;
    try {
      showAllSitePerms = false;
      sessionTouchedPerms.clear();
      const updated = await invoke<SiteInfoSnapshot>("reset_site_permissions", { host: originKey });
      renderSiteInfoSnapshot(updated, "Permissions reset · reload if needed");
    } catch (err) {
      logDiagnosticWarn("reset_site_permissions failed", err);
    }
  });

  clearSiteDataBtn.addEventListener("click", async () => {
    const info = currentSiteInfo;
    if (!info?.host) return;
    clearSiteDataBtn.disabled = true;
    try {
      const updated = await invoke<SiteInfoSnapshot>("clear_site_data", {
        url: info.url,
        host: info.host,
      });
      renderSiteInfoSnapshot(updated, "Site data cleared · reload to refresh");
    } catch (err) {
      logDiagnosticWarn("clear_site_data failed", err);
      clearSiteDataBtn.disabled = false;
    }
  });

  siteInfoReloadBtn.addEventListener("click", async () => {
    siteInfoReloadBanner.hidden = true;
    try {
      const next = await invoke<ShellSnapshot>("reload_or_stop");
      options.render(next);
    } catch (err) {
      logDiagnosticWarn("reload_or_stop failed", err);
    }
  });

  // Wire up live permission prompt buttons (guarded against clickjacking/occlusion)
  permAllowBtn.addEventListener("click", (ev) => void resolvePermissionPrompt("allow", ev));
  permBlockBtn.addEventListener("click", (ev) => void resolvePermissionPrompt("block", ev));
  permDismissBtn.addEventListener("click", (ev) => void resolvePermissionPrompt("dismiss", ev));
  new MutationObserver(() => {
    if (activePromptId !== null) syncPermissionPromptInteractivity();
  }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["open"] });
  window.addEventListener("focus", syncPermissionPromptInteractivity);
  window.addEventListener("blur", syncPermissionPromptInteractivity);
  document.addEventListener("visibilitychange", syncPermissionPromptInteractivity);
  permissionPromptEl.addEventListener("animationend", () => {
    if (!permissionPromptEl.hidden) {
      options.alignBackdrop();
      options.syncInput(true);
    }
  });

  // Wire up Settings Delete Data trigger
  settingsDeleteDataBtn.addEventListener("click", () => openDeleteDataDialog());

  // Wire up Delete Browsing Data modal
  deleteDataRangeSelect.addEventListener("change", () => void refreshBrowsingDataSummary());
  for (const chk of [
    chkDeleteHistory,
    chkDeleteCookies,
    chkDeleteCache,
    chkDeleteDownloads,
    chkDeletePermissions,
    chkDeleteWallpapers,
  ]) {
    chk.addEventListener("change", updateDeleteConfirmState);
  }
  closeDeleteDataBtn.addEventListener("click", () => closeDeleteDataDialog());
  cancelDeleteDataBtn.addEventListener("click", () => closeDeleteDataDialog());
  deleteDataDialog.addEventListener("click", (event) => {
    if (isBackdropClick(deleteDataDialog, event)) {
      closeDeleteDataDialog();
    }
  });
  deleteDataDialog.addEventListener("close", () => {
    options.alignBackdrop();
    options.syncInput(true);
    if (options.state()?.activePage.kind === "web") {
      options.restoreContentFocus();
    }
  });

  confirmDeleteDataBtn.addEventListener("click", async () => {
    if (deleteBusy) return;
    const privateMode = Boolean(options.state()?.privateMode);
    const request: DeleteBrowsingDataRequest = {
      timeRange: deleteDataRangeSelect.value as BrowsingDataTimeRange,
      history: !privateMode && chkDeleteHistory.checked,
      cookiesAndSiteData: chkDeleteCookies.checked,
      cachedImagesAndFiles: chkDeleteCache.checked,
      downloadHistory: chkDeleteDownloads.checked,
      sitePermissions: chkDeletePermissions.checked,
      wallpaperCache: !privateMode && chkDeleteWallpapers.checked,
    };

    deleteBusy = true;
    confirmDeleteDataBtn.disabled = true;
    confirmDeleteDataBtn.textContent = "Deleting…";
    deleteDataStatus.hidden = true;

    try {
      const res = await invoke<DeleteBrowsingDataResult>("delete_browsing_data", { request });
      const summaryParts: string[] = [];
      if (res.clearedHistory > 0) summaryParts.push(`${res.clearedHistory} history`);
      if (res.clearedCookies) summaryParts.push("cookies & site data");
      if (res.clearedCache) summaryParts.push("cache");
      if (res.clearedDownloads > 0) summaryParts.push(`${res.clearedDownloads} downloads`);
      if (res.clearedPermissions > 0) summaryParts.push(`${res.clearedPermissions} site permissions`);
      if (res.clearedWallpapers > 0) summaryParts.push(`${res.clearedWallpapers} wallpapers`);
      deleteDataStatus.textContent =
        summaryParts.length > 0
          ? `Cleared ${summaryParts.join(", ")}.`
          : "Selected browsing data cleared.";
      deleteDataStatus.hidden = false;
      await refreshBrowsingDataSummary();
      window.setTimeout(() => {
        if (deleteDataDialog.open) closeDeleteDataDialog();
      }, 650);
    } catch (err) {
      deleteDataStatus.textContent = `Could not clear data: ${String(err)}`;
      deleteDataStatus.hidden = false;
    } finally {
      deleteBusy = false;
      confirmDeleteDataBtn.textContent = "Delete data";
      updateDeleteConfirmState();
    }
  });

  return {
    siteInfoBtn,
    viewSiteInfo,
    permissionPromptEl,
    renderSiteInfoTrigger,
    refreshSiteInfo,
    renderPermissionPrompt,
    renderSettingsPrivacy,
    openDeleteDataDialog,
    closeDeleteDataDialog,
    isDeleteDataOpen,
  };
}
