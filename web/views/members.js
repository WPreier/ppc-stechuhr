// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

import { busy, dialog, field, formDialog, h, iconButton, select, toast } from "../ui.js";

const ROLES = ["owner", "admin", "manager", "accountant", "member", "kiosk"];

export async function membersView(app) {
  const { t, api } = app;
  const manage = app.can("manageMembers");
  const assignable = ROLES.filter((r) => r !== "owner" || app.org.role === "owner");
  const members = h("ul.rows");
  const invitations = h("div");
  let mailEnabled = false;
  const roleSelect = (value) => select(assignable.map((r) => [r, t(`ui.role.${r}`)]), value);

  async function load() {
    const [list, open] = await Promise.all([
      api.get(app.path("/members")),
      manage ? api.get(app.path("/invitations")) : { invitations: [] },
    ]);
    mailEnabled = Boolean(open.mail_enabled);
    members.replaceChildren(...list.members.map(memberRow));
    invitations.replaceChildren(
      open.invitations.length
        ? h("ul.rows", {}, open.invitations.map(invitationRow))
        : h("p.empty", {}, t("ui.invitations.empty")),
    );
  }

  function memberRow(m) {
    const self = m.user_id === app.me.id;
    const disabled = m.status !== "active";
    // Disabled by operations for all organisations (ppc-time-ctl user disable).
    const state = m.account_disabled ? t("error.account_disabled") : disabled && t("ui.members.disabled");
    return h(
      state ? "li.row.muted" : "li.row",
      {},
      h(
        "div.row-main",
        {},
        h("span.row-title", {}, m.name),
        h(
          "span.row-meta",
          {},
          [m.email, t(`ui.role.${m.role}`), state].filter(Boolean).join(" · "),
        ),
      ),
      manage &&
        !self &&
        assignable.includes(m.role) &&
        h("div.row-actions", {}, iconButton("edit", `${t("ui.common.edit")}: ${m.name}`, () => edit(m))),
    );
  }

  function edit(m) {
    const role = roleSelect(m.role);
    const status = select([["active", t("ui.members.active")], ["disabled", t("ui.members.disabled")]], m.status);
    formDialog(
      t,
      { title: m.name },
      async () => {
        await api.patch(app.path(`/members/${m.user_id}`), { role: role.value, status: status.value });
        await load();
      },
      field(t("ui.members.role"), role),
      field(t("ui.members.status"), status),
    );
  }

  function invitationRow(i) {
    return h(
      i.expired ? "li.row.muted" : "li.row",
      {},
      h(
        "div.row-main",
        {},
        h("span.row-title", {}, i.email),
        h(
          "span.row-meta",
          {},
          `${t(`ui.role.${i.role}`)} · `,
          i.expired ? t("ui.invitations.expired") : t("ui.invitations.expires", { date: app.date(i.expires_at) }),
          i.mail && ` · ${t(`ui.mail.${i.mail}`)}`,
        ),
      ),
      assignable.includes(i.role) &&
        h(
          "div.row-actions",
          {},
          h(
            "button.quiet",
            {
              type: "button",
              onclick: (e) =>
                busy(e.currentTarget, async () => {
                  await api.post(app.path(`/invitations/${i.id}/revoke`));
                  await load();
                }).catch((x) => toast(x.message, { error: true })),
            },
            t("ui.invitations.revoke"),
          ),
        ),
    );
  }

  function invite() {
    const email = h("input", { type: "email", required: true, maxlength: "254" });
    const role = roleSelect("member");
    const delivery = select([["email", t("ui.invitations.by_email")], ["link", t("ui.invitations.by_link")]], "email");
    let created;
    const el = formDialog(
      t,
      { title: t("ui.invitations.new"), label: t("ui.invitations.new") },
      async () => {
        created = await api.post(app.path("/invitations"), {
          email: email.value,
          role: role.value,
          delivery: mailEnabled ? delivery.value : "link",
        });
        await load();
      },
      field(t("ui.login.email"), email),
      field(t("ui.members.role"), role),
      mailEnabled && field(t("ui.invitations.delivery"), delivery),
    );
    el.addEventListener("close", () => {
      if (created?.token) showLink(created);
      else if (created) toast(t("ui.invitations.sent", { email: created.email }));
    });
  }

  /** The token is shown only once; the inviting person passes on the link. */
  function showLink({ email, token, expires_at: expires }) {
    const link = `${location.origin}/#/invite/${token}`;
    const input = h("input", { type: "text", readonly: true, value: link, onfocus: (e) => e.target.select() });
    dialog(t("ui.invitations.link"), (close) =>
      h(
        "div",
        {},
        h("p", {}, t("ui.invitations.link_hint", { email, date: app.date(expires) })),
        field(t("ui.invitations.link"), input),
        h(
          "div.form-buttons",
          {},
          h("button", { type: "button", onclick: close }, t("ui.common.close")),
          h(
            "button.primary",
            {
              type: "button",
              onclick: async () => {
                input.select();
                try {
                  await navigator.clipboard.writeText(link);
                  toast(t("ui.common.copied"));
                } catch {
                  // clipboard blocked: the link is selected and can be copied by hand
                }
              },
            },
            t("ui.common.copy"),
          ),
        ),
      ),
    );
  }

  await load();
  return h(
    "section",
    {},
    h(
      "div.head",
      {},
      h("h1", {}, t("ui.members.title")),
      manage && h("button.primary", { type: "button", onclick: invite }, t("ui.invitations.new")),
    ),
    h("div.card", {}, members),
    manage && h("h2", {}, t("ui.invitations.title")),
    manage && h("div.card", {}, invitations),
  );
}
