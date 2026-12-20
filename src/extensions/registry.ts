import { EXTENSION_PERMISSION_LABELS, type BuiltInExtensionManifest } from "./types";
import { betterMarksManifest } from "./bettermarks/manifest";

const BUILT_IN_EXTENSIONS: BuiltInExtensionManifest[] = [betterMarksManifest];

export function listBuiltInExtensions(): readonly BuiltInExtensionManifest[] {
  return BUILT_IN_EXTENSIONS;
}

export function getBuiltInExtension(id: string): BuiltInExtensionManifest | undefined {
  return BUILT_IN_EXTENSIONS.find((ext) => ext.id === id);
}

export function renderExtensionsPopupList(
  container: HTMLElement,
  options: {
    shortcutHints?: Record<string, string>;
    disabledIds?: ReadonlySet<string>;
    onLaunch: (extensionId: string) => void;
  },
): void {
  container.replaceChildren();
  const extensions = listBuiltInExtensions();
  for (const ext of extensions) {
    const isDisabled = options.disabledIds?.has(ext.id) ?? false;
    const row = document.createElement("button");
    row.type = "button";
    row.className = "extension-row";
    row.dataset.extensionId = ext.id;
    row.setAttribute("role", "menuitem");
    row.disabled = isDisabled;
    const permList = ext.permissions.map((p) => `• ${EXTENSION_PERMISSION_LABELS[p]}`).join("\n");
    row.title = isDisabled
      ? `${ext.name} is temporarily disabled by a signed Nimble security update.`
      : `${ext.name} v${ext.version} (Built-in)\nPermissions:\n${permList}`;

    const iconWrap = document.createElement("span");
    iconWrap.className = "extension-row-icon";
    iconWrap.setAttribute("aria-hidden", "true");

    const iconMask = document.createElement("span");
    iconMask.className = "extension-row-icon-mask";
    iconMask.style.webkitMaskImage = `url("${ext.iconUrl}")`;
    iconMask.style.maskImage = `url("${ext.iconUrl}")`;
    iconWrap.append(iconMask);

    const meta = document.createElement("span");
    meta.className = "extension-row-meta";

    const name = document.createElement("span");
    name.className = "extension-row-name";
    name.textContent = isDisabled ? `${ext.name} (Disabled)` : ext.name;

    const desc = document.createElement("span");
    desc.className = "extension-row-desc";
    desc.textContent = isDisabled
      ? "Disabled by signed security policy"
      : `${ext.description} · Built-in (${ext.permissions.length} scoped permissions)`;

    meta.append(name, desc);

    row.append(iconWrap, meta);

    const hint = !isDisabled ? (options.shortcutHints?.[ext.id] ?? ext.shortcutHint) : undefined;
    if (hint) {
      const kbd = document.createElement("span");
      kbd.className = "shortcut-hint extension-row-shortcut";
      kbd.textContent = hint;
      row.append(kbd);
    }

    row.addEventListener("click", () => {
      if (isDisabled) return;
      options.onLaunch(ext.id);
    });

    container.append(row);
  }
}
