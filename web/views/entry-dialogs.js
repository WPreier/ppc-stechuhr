// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Dialogs for changing, adding and voiding time entries. */

import { dayKey, fromInput, snapStart, toInput } from "../time.js";
import { field, formDialog, h } from "../ui.js";
import { entryFields } from "./entry-fields.js";

/**
 * Changes an entry or, without `entry`, adds time later. `entries` are the entries around it, `done`
 * runs after saving. `other` is `{id, name}` if the time belongs to another person (needs a reason).
 * `times` are `[start, end]` to begin with instead of the stored ones; `remove` adds a button for voiding.
 */
export function entryDialog(app, catalog, { entry, entries, other, times, remove, done }) {
  const { t, api, zone } = app;
  const fields = entryFields(app, catalog, { follow: !entry, running: Boolean(entry && !entry.end_at) });
  if (entry) fields.set(entry);
  const input = (value, required) =>
    h("input", { type: "datetime-local", required, value, max: toInput(api.now() + 60_000, zone) });
  const now = api.now();
  const last = entries.findLast((e) => e.end_at && !e.voided_at && dayKey(e.end_at, zone) === dayKey(now, zone));
  const initial = entry
    ? [toInput(entry.start_at, zone), entry.end_at ? toInput(entry.end_at, zone) : ""]
    : [toInput(last?.end_at ?? now - 3_600_000, zone), toInput(now, zone)];
  const shown = times ? times.map((x) => (x ? toInput(x, zone) : "")) : initial;
  const start = input(shown[0], true);
  const end = input(shown[1], !entry || Boolean(entry.end_at));
  const reason = reasonField(t);

  return formDialog(
    t,
    {
      title: [t(entry ? "ui.entries.edit" : "ui.entries.add"), other?.name].filter(Boolean).join(": "),
      more: (close) => (remove ? [h("button.danger", { type: "button", onclick: () => (close(), remove()) }, t("ui.entries.void"))] : []),
    },
    async () => {
      const values = fields.read();
      const startAt = snapStart(fromInput(start.value, zone), entries, entry?.id);
      const endAt = end.value ? fromInput(end.value, zone) : null;
      if (!entry) {
        await api.post(app.path("/time-entries"), {
          ...values,
          start_at: startAt,
          end_at: endAt,
          ...(other && { user_id: other.id, reason: reason.input.value }),
        });
      } else {
        // Send only what changed: untouched times keep their seconds this way.
        const patch = Object.fromEntries(
          Object.entries(values).filter(([k, v]) => String(v ?? "") !== String(entry[k] ?? "")),
        );
        if (start.value !== initial[0]) patch.start_at = startAt;
        if (end.value !== initial[1] && endAt) patch.end_at = endAt;
        if (other) patch.reason = reason.input.value;
        if (Object.keys(patch).length > (other ? 1 : 0)) {
          await api.patch(app.path(`/time-entries/${entry.id}`), patch);
        }
      }
      await done();
    },
    ...fields.elements,
    h("div.pair", {}, field(t("ui.entries.start"), start), field(t("ui.entries.end"), end)),
    other && reason.el,
  );
}

/** Voids an entry after asking for the reason. */
export function voidDialog(app, entry, done) {
  const { t } = app;
  const what = h("p", {}, h("strong", {}, entry.description || t("ui.entries.no_description")), " · ", app.date(entry.start_at));
  return reasonDialog(app, what, async (reason) => {
    await app.api.post(app.path(`/time-entries/${entry.id}/void`), { reason });
    await done();
  });
}

/** Asks for the reason for voiding what `what` describes. */
export function reasonDialog({ t }, what, submit) {
  const reason = reasonField(t);
  return formDialog(
    t,
    { title: t("ui.entries.void"), label: t("ui.entries.void"), danger: true },
    () => submit(reason.input.value),
    what,
    h("p", {}, t("ui.entries.void_hint")),
    reason.el,
  );
}

function reasonField(t) {
  const input = h("input", { type: "text", required: true, minlength: "3", maxlength: "500" });
  return { input, el: field(t("ui.entries.reason"), input) };
}
