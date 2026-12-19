<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0001: Sprache und Laufzeit des Servers

**Status:** vorgeschlagen

## Kontext
Der Server soll unter Linux laufen, möglichst wenige externe Abhängigkeiten haben
und maximal betriebssicher sein. Im PPC-Ökosystem gibt es Go (M-Con, tannbru,
secure-acme-dns) und Rust (SeDat, Seda).

## Optionen
| | Go | Rust |
|-|----|------|
| Standardbibliothek | HTTP-Server, TLS, Krypto, JSON, SQL-Schnittstelle, slog — alles enthalten | HTTP/TLS/async nur über Crates (tokio, hyper, rustls …) → großer Abhängigkeitsbaum |
| Speichersicherheit | GC, speichersicher | speichersicher ohne GC |
| Build | ein statisches Binary, schnelle Builds, reproduzierbar mit `-trimpath` | statisch möglich, längere Builds |
| Wiederverwendung | HMAC-v2-Client aus M-Con/tannbru-Muster direkt übertragbar | PROXY-Parser/Hardening aus Seda |

## Entscheidung (Vorschlag)
**Go**, weil eine Geschäftsanwendung mit REST-API, Berichten und Datenbank mit der
Go-Standardbibliothek fast ohne Fremdmodule auskommt. Das erfüllt die Vorgabe
„möglichst wenige externe Abhängigkeiten“ am besten. Edge-Härtung bleibt bei SeDat (Rust).

## Konsequenzen
- Toolchain-Version wird in `go.mod` (`toolchain`) fixiert.
- Landlock/Seccomp optional über `golang.org/x/sys`.
