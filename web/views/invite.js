// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

import { field, form, h, toast } from "../ui.js";
import { gate, loginForm } from "./login.js";

/**
 * Einladung annehmen. Das Token steht im Fragment der Adresse und gelangt so weder in
 * Server-Protokolle noch in Referrer.
 */
export function inviteView(app, token) {
  const { t, api } = app;
  document.title = `${t("ui.invitations.accept")} · PPC-Stechuhr`;

  const joined = async (organization) => {
    history.replaceState(null, "", "#/");
    await app.enter();
    app.selectOrg(organization);
    toast(t("ui.invitations.joined"));
  };
  const acceptExisting = async () => {
    const result = await api.post("/me/invitations/accept", { token });
    await joined(result.organization_id);
  };

  if (app.me) {
    return gate(
      app,
      t("ui.invitations.accept"),
      h("p", {}, app.me.email),
      form(
        {
          label: t("ui.invitations.accept"),
          buttons: [h("button", { type: "button", onclick: () => (location.hash = "#/") }, t("ui.common.cancel"))],
        },
        acceptExisting,
      ),
    );
  }

  const name = h("input", { type: "text", name: "name", autocomplete: "name", required: true, maxlength: "200" });
  const password = h("input", { type: "password", autocomplete: "new-password", required: true, minlength: "12" });
  const repeat = h("input", { type: "password", autocomplete: "new-password", required: true });
  const create = form(
    { label: t("ui.invitations.new_account") },
    async () => {
      if (password.value !== repeat.value) throw new Error(t("ui.settings.password_mismatch"));
      const result = await api.post("/invitations/accept", { token, name: name.value, password: password.value });
      const session = await api.post("/auth/login", { email: result.email, password: password.value, client: "web" });
      api.csrf = session.csrf_token;
      app.keepLanguage();
      await joined(result.organization_id);
    },
    field(t("ui.projects.name"), name),
    field(t("ui.settings.new_password"), password),
    field(t("ui.settings.password_repeat"), repeat),
  );
  const existing = h(
    "details",
    {},
    h("summary", {}, t("ui.invitations.have_account")),
    // Erst anmelden, dann annehmen; scheitert die Annahme, bleibt die Person angemeldet.
    loginForm(app, {
      done: async () => {
        await app.reloadMe();
        await acceptExisting();
      },
    }),
  );
  return gate(app, t("ui.invitations.accept"), create, existing);
}
