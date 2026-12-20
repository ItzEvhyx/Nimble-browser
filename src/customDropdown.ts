export interface CustomDropdownHandle {
  sync: () => void;
  close: (restoreFocus?: boolean) => void;
}

let activeCloseFn: (() => void) | null = null;

export function enhanceNativeSelect(selectEl: HTMLSelectElement): CustomDropdownHandle {
  const wrapper = document.createElement("div");
  wrapper.className = "nimble-dropdown";

  const trigger = document.createElement("button");
  trigger.type = "button";
  trigger.className = "nimble-dropdown-trigger";
  trigger.setAttribute("role", "combobox");
  trigger.setAttribute("aria-haspopup", "listbox");
  trigger.setAttribute("aria-expanded", "false");

  const labelEl = document.createElement("span");
  labelEl.className = "nimble-dropdown-label";

  const chevron = document.createElement("span");
  chevron.className = "nimble-dropdown-chevron";
  chevron.setAttribute("aria-hidden", "true");
  chevron.innerHTML = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>`;

  trigger.append(labelEl, chevron);

  const menu = document.createElement("div");
  menu.className = "nimble-dropdown-menu";
  menu.setAttribute("role", "listbox");
  menu.id = selectEl.id + "-options";
  trigger.setAttribute("aria-controls", menu.id);
  menu.hidden = true;

  // Associate existing <label for="selectId"> with the visible trigger.
  if (selectEl.id) {
    const label = document.querySelector<HTMLLabelElement>(`label[for="${selectEl.id}"]`);
    if (label) {
      const labelId = `${selectEl.id}-label`;
      label.id = label.id || labelId;
      trigger.setAttribute("aria-labelledby", label.id);
      label.addEventListener("click", (event) => {
        event.preventDefault();
        trigger.focus();
        toggle();
      });
    }
  }

  selectEl.classList.add("nimble-dropdown-native");
  selectEl.tabIndex = -1;
  selectEl.setAttribute("aria-hidden", "true");

  const parent = selectEl.parentNode;
  if (parent) {
    parent.insertBefore(wrapper, selectEl);
  }
  wrapper.append(selectEl, trigger, menu);

  let isOpen = false;

  const rebuildOptions = (): HTMLButtonElement[] => {
    const buttons: HTMLButtonElement[] = [];
    for (const opt of Array.from(selectEl.options)) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "nimble-dropdown-option";
      btn.setAttribute("role", "option");
      btn.dataset.value = opt.value;
      const selected = opt.value === selectEl.value;
      btn.setAttribute("aria-selected", String(selected));
      btn.classList.toggle("is-selected", selected);

      const textSpan = document.createElement("span");
      textSpan.className = "nimble-dropdown-option-label";
      textSpan.textContent = opt.textContent ?? opt.value;

      const checkSpan = document.createElement("span");
      checkSpan.className = "nimble-dropdown-check";
      checkSpan.setAttribute("aria-hidden", "true");
      checkSpan.innerHTML = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12.5 4.2 4.2L19 7"/></svg>`;

      btn.append(textSpan, checkSpan);
      btn.addEventListener("click", () => {
        const changed = selectEl.value !== opt.value;
        selectEl.value = opt.value;
        sync();
        close(true);
        if (changed) {
          selectEl.dispatchEvent(new Event("change", { bubbles: true }));
        }
      });
      buttons.push(btn);
    }
    menu.replaceChildren(...buttons);
    return buttons;
  };

  const sync = (): void => {
    trigger.disabled = selectEl.disabled;
    const currentOpt =
      Array.from(selectEl.options).find((o) => o.value === selectEl.value) ?? selectEl.options[0];
    labelEl.textContent = currentOpt?.textContent ?? "";
    for (const btn of menu.querySelectorAll<HTMLButtonElement>(".nimble-dropdown-option")) {
      const selected = btn.dataset.value === selectEl.value;
      btn.setAttribute("aria-selected", String(selected));
      btn.classList.toggle("is-selected", selected);
    }
  };

  const positionMenu = (): void => {
    const rect = trigger.getBoundingClientRect();
    const minWidth = Math.max(rect.width, 190);
    const maxWidth = Math.min(280, window.innerWidth - 24);
    const width = Math.min(Math.max(minWidth, rect.width), maxWidth);
    const spaceBelow = window.innerHeight - rect.bottom - 16;
    const spaceAbove = rect.top - 16;
    const openUp = spaceBelow < 200 && spaceAbove > spaceBelow;
    const maxHeight = Math.max(120, Math.min(280, openUp ? spaceAbove : spaceBelow));
    const left = Math.max(12, Math.min(rect.right - width, window.innerWidth - width - 12));

    menu.style.width = `${Math.round(width)}px`;
    menu.style.maxHeight = `${Math.round(maxHeight)}px`;
    menu.style.left = `${Math.round(left)}px`;
    if (openUp) {
      menu.style.top = "";
      menu.style.bottom = `${Math.round(window.innerHeight - rect.top + 6)}px`;
    } else {
      menu.style.bottom = "";
      menu.style.top = `${Math.round(rect.bottom + 6)}px`;
    }
  };

  const close = (restoreFocus = false): void => {
    if (!isOpen) return;
    isOpen = false;
    menu.hidden = true;
    wrapper.classList.remove("is-open");
    trigger.setAttribute("aria-expanded", "false");
    if (activeCloseFn === closeSelf) {
      activeCloseFn = null;
    }
    if (restoreFocus) {
      trigger.focus();
    }
  };

  const closeSelf = () => close(false);

  const open = (): void => {
    if (selectEl.disabled) return;
    if (activeCloseFn && activeCloseFn !== closeSelf) {
      activeCloseFn();
    }
    rebuildOptions();
    positionMenu();
    isOpen = true;
    menu.hidden = false;
    wrapper.classList.add("is-open");
    trigger.setAttribute("aria-expanded", "true");
    activeCloseFn = closeSelf;
    const selectedBtn = menu.querySelector<HTMLButtonElement>('[aria-selected="true"]');
    selectedBtn?.scrollIntoView({ block: "nearest" });
    selectedBtn?.focus();
  };

  const toggle = (): void => {
    if (isOpen) close(true);
    else open();
  };

  trigger.addEventListener("click", (event) => {
    event.stopPropagation();
    toggle();
  });

  trigger.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp" || event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      open();
    }
  });

  menu.addEventListener("keydown", (event) => {
    const items = Array.from(menu.querySelectorAll<HTMLButtonElement>(".nimble-dropdown-option"));
    if (items.length === 0) return;
    const idx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "Escape") {
      event.preventDefault();
      close(true);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      items[(idx + 1 + items.length) % items.length]?.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      items[(idx - 1 + items.length) % items.length]?.focus();
    } else if (event.key === "Home") {
      event.preventDefault();
      items[0]?.focus();
    } else if (event.key === "End") {
      event.preventDefault();
      items[items.length - 1]?.focus();
    } else if (event.key === "Tab") {
      close(false);
    }
  });

  document.addEventListener("pointerdown", (event) => {
    if (!isOpen) return;
    if (!wrapper.contains(event.target as Node)) {
      close(false);
    }
  });

  window.addEventListener(
    "scroll",
    (event) => {
      if (!isOpen) return;
      if (event.target === menu || (event.target instanceof Node && menu.contains(event.target))) {
        return;
      }
      positionMenu();
    },
    true,
  );

  window.addEventListener("resize", () => {
    if (isOpen) positionMenu();
  });

  sync();
  return { sync, close };
}
