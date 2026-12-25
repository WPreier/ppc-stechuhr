// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Amounts and rates, without DOM. Amounts are whole cents. */

/** `85`, `85,5` or `85.50` with at most `digits` before the point → cents; `null` if it is not an amount. Thousands separators are refused because they are ambiguous. */
export function parseMoney(text, digits = 6) {
  const match = text.trim().match(/^(\d+)(?:[.,](\d{1,2}))?$/);
  return match && match[1].length <= digits ? Number(match[1]) * 100 + Number((match[2] ?? "").padEnd(2, "0")) : null;
}

/** Cents → text for an input field in the notation of the language. */
export function moneyInput(cents, i18n) {
  return i18n.number(cents / 100, { minimumFractionDigits: 2, useGrouping: false });
}

export function money(cents, currency, i18n) {
  return i18n.number(cents / 100, { style: "currency", currency, minimumFractionDigits: 2 });
}

/**
 * Rates of one kind for one subject (`null` for the organisation) out of those of `GET /rates`, the latest first:
 * all of them, the one that applies on the day `today` and the next one to come.
 */
export function ratesOf(rates, kind, subject, today) {
  const all = rates.filter((r) => r.kind === kind && r.subject_id === subject);
  return {
    all,
    current: all.find((r) => r.valid_from <= today),
    next: all.findLast((r) => r.valid_from > today),
  };
}
