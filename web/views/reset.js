// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Forgotten password: request a link by email and choose a new password with it. */

import { field, form, h } from "../ui.js";
import { gate } from "./login.js";

const back = (app) =>
  h("button", { type: "button", onclick: () => (location.hash = "#/") }, app.t("ui.reset.back"));

/** Without `token` the page asks for the address, with it for the new password. */
export function resetView(app, token) {
  const { t } = app;
  document.title = `${t("ui.reset.title")} · PPC-Time`;
  return gate(app, t("ui.reset.title"), token ? choose(app, token) : request(app));
}

function request(app) {
  const { t, api } = app;
  const email = h("input", { type: "email", name: "email", autocomplete: "username", required: true });
  const el = form(
    { label: t("ui.reset.send"), buttons: [back(app)] },
    async () => {
      await api.post("/auth/password-reset", { email: email.value });
      // The same answer for every address: nobody finds out here who has an account.
      const note = h("p.note", { role: "status", tabindex: "-1" }, t("ui.reset.sent"));
      el.replaceWith(note, h("div.form-buttons", {}, back(app)));
      note.focus();
    },
    h("p", {}, t("ui.reset.hint")),
    field(t("ui.login.email"), email),
  );
  return el;
}

function choose(app, token) {
  const { t, api } = app;
  const password = h("input", { type: "password", autocomplete: "new-password", required: true, minlength: "12" });
  const repeat = h("input", { type: "password", autocomplete: "new-password", required: true });
  return form(
    { label: t("ui.common.save"), buttons: [back(app)] },
    async () => {
      if (password.value !== repeat.value) throw new Error(t("ui.settings.password_mismatch"));
      await api.post("/auth/password-reset/confirm", { token, password: password.value });
      // All sessions have ended, also one that may still be open in this browser.
      api.csrf = null;
      app.me = null;
      app.notice = t("ui.reset.done");
      history.replaceState(null, "", "#/");
      app.render();
    },
    field(t("ui.settings.new_password"), password),
    field(t("ui.settings.password_repeat"), repeat),
  );
}
