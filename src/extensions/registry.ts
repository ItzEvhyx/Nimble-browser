import type { BuiltInExtensionManifest } from "./types";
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
    onLaunch: (extensionId: string) => void;
  },
): void {
  container.replaceChildren();
  const extensions = listBuiltInExtensions();
  for (const ext of extensions) {
    const row = document.createElement("button");
    row.type = "button";
    row.className = "extension-row";
    row.dataset.extensionId = ext.id;
    row.setAttribute("role", "menuitem");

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
    name.textContent = ext.name;

    const desc = document.createElement("span");
    desc.className = "extension-row-desc";
    desc.textContent = ext.description;

    meta.append(name, desc);

    row.append(iconWrap, meta);

    const hint = options.shortcutHints?.[ext.id] ?? ext.shortcutHint;
    if (hint) {
      const kbd = document.createElement("span");
      kbd.className = "shortcut-hint extension-row-shortcut";
      kbd.textContent = hint;
      row.append(kbd);
    }

    row.addEventListener("click", () => {
      options.onLaunch(ext.id);
    });

    container.append(row);
  }
}
