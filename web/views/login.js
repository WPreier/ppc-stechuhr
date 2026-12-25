// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

import { field, form, h } from "../ui.js";

/** Fields for email, password and, once the server requires it, the one-time code. */
export function loginForm(app, { email = "", done }) {
  const { t, api } = app;
  const mail = h("input", { type: "email", name: "email", autocomplete: "username", required: true, value: email });
  const password = h("input", { type: "password", name: "password", autocomplete: "current-password", required: true });
  const code = h("input.code", {
    type: "text",
    name: "totp",
    inputmode: "numeric",
    autocomplete: "one-time-code",
    pattern: "[0-9 ]{6,7}",
    maxlength: "7",
  });
  const codeField = field(t("ui.login.code"), code, t("ui.login.code_hint"));
  codeField.hidden = true;

  return form(
    { label: t("ui.login.title") },
    async () => {
      const totp = code.value.replaceAll(" ", "");
      try {
        const session = await api.post("/auth/login", {
          email: mail.value,
          password: password.value,
          client: "web",
          ...(codeField.hidden ? {} : { totp }),
        });
        api.csrf = session.csrf_token;
      } catch (e) {
        if (e.code === "mfa_required") {
          codeField.hidden = false;
          code.required = true;
          code.focus();
          return;
        }
        if (!codeField.hidden) code.select();
        throw e;
      }
      await done();
    },
    field(t("ui.login.email"), mail),
    field(t("ui.login.password"), password),
    codeField,
  );
}

/** Frame for pages without sign-in. */
export function gate(app, title, ...children) {
  return h(
    "main.gate",
    {},
    h("div.gate-language", {}, app.languageSelect({ compact: true })),
    h("section.card", {}, h("p.brand", {}, "PPC-Time"), h("h1", {}, title), ...children),
  );
}

export function loginView(app) {
  const forgot = h("p", { hidden: true }, h("a", { href: "#/reset" }, app.t("ui.reset.forgot")));
  // Only if the server can send emails; without an answer the link stays away.
  app.api
    .get("/auth/options")
    .then((o) => (forgot.hidden = !o.password_reset))
    .catch(() => {});
  document.title = `${app.t("ui.login.title")} · PPC-Time`;
  return gate(
    app,
    app.t("ui.login.title"),
    app.notice && h("p.note", { role: "status" }, app.notice),
    loginForm(app, { done: () => app.enter() }),
    forgot,
  );
}
