// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

import { qrMatrix } from "../qr.js";
import { field, form, h, qrImage, toast } from "../ui.js";

export async function settingsView(app) {
  const { t, me } = app;
  return h(
    "div.stack",
    {},
    h("h1", {}, t("ui.nav.settings")),
    h(
      "section.card",
      {},
      h("h2", {}, t("ui.settings.account")),
      h("p", {}, h("strong", {}, me.name), h("br"), me.email),
      app.org && h("p", {}, `${app.org.name} · ${t(`ui.role.${app.org.role}`)}`),
      app.languageSelect(),
    ),
    h("section.card", {}, h("h2", {}, t("ui.settings.password")), passwordForm(app)),
    h("section.card", {}, h("h2", {}, t("ui.settings.totp_title")), totp(app)),
  );
}

const newPassword = () =>
  h("input", { type: "password", autocomplete: "new-password", required: true, minlength: "12" });
const currentPassword = () => h("input", { type: "password", autocomplete: "current-password", required: true });

function passwordForm({ t, api, me }) {
  const current = currentPassword();
  const next = newPassword();
  const repeat = newPassword();
  const el = form(
    { label: t("ui.settings.password") },
    async () => {
      if (next.value !== repeat.value) throw new Error(t("ui.settings.password_mismatch"));
      await api.post("/me/password", { current_password: current.value, new_password: next.value });
      el.reset();
      toast(t("ui.settings.password_changed"));
    },
    // For password managers: which account the new password belongs to.
    h("input", { type: "email", autocomplete: "username", value: me.email, hidden: true, readonly: true }),
    field(t("ui.settings.current_password"), current),
    field(t("ui.settings.new_password"), next),
    field(t("ui.settings.password_repeat"), repeat),
  );
  return el;
}

function totp(app) {
  const { t, api, me } = app;
  if (me.mfa_enabled) return h("p.ok", {}, t("ui.settings.totp_on"));
  const box = h("div");
  const current = currentPassword();
  box.append(
    form(
      { label: t("ui.settings.totp") },
      async () => {
        const setup = await api.post("/me/totp/setup", { current_password: current.value });
        box.replaceChildren(confirmForm(setup));
        box.querySelector("input").focus();
      },
      field(t("ui.settings.current_password"), current),
    ),
  );
  return box;

  function confirmForm({ secret, otpauth_uri: uri }) {
    const code = h("input.code", {
      type: "text",
      inputmode: "numeric",
      autocomplete: "one-time-code",
      pattern: "[0-9 ]{6,7}",
      maxlength: "7",
      required: true,
    });
    return form(
      { label: t("ui.settings.totp_confirm") },
      async () => {
        await api.post("/me/totp/confirm", { code: code.value.replaceAll(" ", "") });
        await app.reloadMe();
        toast(t("ui.settings.totp_on"));
        app.render();
      },
      h("p", {}, t("ui.settings.totp_scan")),
      qrImage(qrMatrix(uri), t("ui.settings.totp_scan")),
      h("p", {}, h("a", { href: uri }, t("ui.settings.totp_open"))),
      h("p", {}, `${t("ui.settings.totp_secret")}: `, h("code", {}, secret.match(/.{1,4}/g).join(" "))),
      field(t("ui.login.code"), code),
    );
  }
}
