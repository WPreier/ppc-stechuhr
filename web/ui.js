// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Small building blocks for the interface. Texts reach the page only through text nodes. */

/** Creates an element: `h("button.primary", { type: "button", onclick }, "Text")`. */
export function h(selector, props = {}, ...children) {
  const [tag, ...classes] = selector.split(".");
  const el = document.createElement(tag);
  if (classes.length) el.className = classes.join(" ");
  for (const [key, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (key.startsWith("on")) el.addEventListener(key.slice(2), value);
    else if (key in el && !key.includes("-") && typeof value !== "string") el[key] = value;
    else el.setAttribute(key, value === true ? "" : value);
  }
  el.append(...children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false));
  return el;
}

const SVG = "http://www.w3.org/2000/svg";
const ICONS = {
  clock: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 7v5l3 2",
  board: "M4 4h7v7H4zM13 4h7v4h-7zM13 11h7v9h-7zM4 14h7v6H4z",
  chart: "M4 20h16M7 16v-5M12 16V5M17 16V9",
  folder: "M3 6h6l2 2h10v11H3z",
  people: "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7M2.5 20c0-3.5 3-6 6.5-6s6.5 2.5 6.5 6M16 4.5a3.5 3.5 0 0 1 0 6M18 14.5c2 .8 3.5 2.8 3.5 5.5",
  gear: "M4 7h9M17 7h3M4 17h3M11 17h9M15 4.5v5M9 14.5v5",
  globe: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M3 12h18M12 3c5 5 5 13 0 18M12 3c-5 5-5 13 0 18",
  play: "M7 5l12 7-12 7z",
  edit: "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3",
  void: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M6 18L18 6",
  left: "M15 5l-7 7 7 7",
  right: "M9 5l7 7-7 7",
};

export function icon(name) {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("icon");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", ICONS[name]);
  svg.append(path);
  return svg;
}

export function qrImage(matrix, label) {
  const quiet = 4;
  const size = matrix.length + 2 * quiet;
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", `0 0 ${size} ${size}`);
  svg.setAttribute("role", "img");
  svg.setAttribute("aria-label", label);
  svg.classList.add("qr");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute(
    "d",
    matrix.flatMap((row, y) => row.map((dark, x) => (dark ? `M${x + quiet} ${y + quiet}h1v1h-1z` : ""))).join(""),
  );
  svg.append(path);
  return svg;
}

export function iconButton(name, label, onclick) {
  return h("button.icon-button", { type: "button", "aria-label": label, title: label, onclick }, icon(name));
}

/** Labelled input field. */
export function field(label, control, hint) {
  return h("label.field", {}, h("span.label", {}, label), control, hint && h("span.hint", {}, hint));
}

export function check(label, checked, onchange) {
  const input = h("input", { type: "checkbox", checked: Boolean(checked), onchange });
  return { input, el: h("label.check", {}, input, h("span", {}, label)) };
}

/** Selection list from `[value, text]`; `null` as a value becomes "". */
export function select(options, value, props = {}) {
  const el = h("select", props, options.map(([v, text]) => new Option(text, v ?? "")));
  el.value = value ?? "";
  return el;
}

/** Disables the button while `action` runs, so that nothing is sent twice. */
export async function busy(button, action) {
  if (button.disabled) return;
  button.disabled = true;
  try {
    await action();
  } finally {
    button.disabled = false;
  }
}

let toastTimer;
/** With an `action` the notice stays until something else is said, or for `seconds`. */
export function toast(text, { error = false, action, seconds = action ? 0 : error ? 8 : 4 } = {}) {
  const box = document.getElementById("toast");
  clearTimeout(toastTimer);
  box.className = error ? "error" : "";
  box.replaceChildren(h("span", {}, text), action ? h("button", { type: "button", onclick: action.run }, action.label) : "");
  // As a popover the notice is also shown above an open dialog.
  box.hidePopover();
  box.showPopover();
  if (seconds) toastTimer = setTimeout(() => box.hidePopover(), seconds * 1000);
}

/**
 * Form with an error line. `submit` may throw; the text of the exception appears in the form.
 * `buttons` are placed next to the main button.
 */
export function form({ label, danger, buttons = [] }, submit, ...children) {
  const error = h("p.form-error", { role: "alert", hidden: true });
  const button = h(danger ? "button.danger" : "button.primary", { type: "submit" }, label);
  const el = h(
    "form",
    {
      onsubmit: (event) => {
        event.preventDefault();
        error.hidden = true;
        busy(button, async () => {
          try {
            await submit();
          } catch (e) {
            error.textContent = e.message;
            error.hidden = false;
          }
        });
      },
    },
    ...children,
    error,
    h("div.form-buttons", {}, ...buttons, button),
  );
  return el;
}

/** Modal dialog. `build(close)` returns the content. */
export function dialog(title, build) {
  const heading = h("h2", { id: "dialog-title" }, title);
  const el = h("dialog", { "aria-labelledby": "dialog-title" });
  const close = () => el.close();
  el.addEventListener("close", () => el.remove());
  el.append(heading, build(close));
  document.body.append(el);
  el.showModal();
  return el;
}

/** Dialog with form and cancel; closes after a successful `submit`. `more(close)` returns further buttons. */
export function formDialog(t, { title, label, danger, more = () => [] }, submit, ...children) {
  return dialog(title, (close) =>
    form(
      {
        label: label ?? t("ui.common.save"),
        danger,
        buttons: [...more(close), h("button", { type: "button", onclick: close }, t("ui.common.cancel"))],
      },
      async () => {
        await submit();
        close();
      },
      ...children,
    ),
  );
}

/** Offers a file for saving. */
export function save(blob, name) {
  const url = URL.createObjectURL(blob);
  h("a", { href: url, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}
