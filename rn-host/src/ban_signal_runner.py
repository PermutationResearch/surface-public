#!/usr/bin/env python3
"""
BanSignalOrchestrator — callable from Node via execSync.
Concrete rules + SQLite persistence.
Prints "health_score: <float>" on stdout.
Also returns suggested adjustments for cross-device coordination.
"""

import json
import sys
import time
import random
import sqlite3
from pathlib import Path
from typing import Optional, Dict, List, Any
from dataclasses import dataclass, field
from enum import Enum

DB_PATH = Path(__file__).parent / "ban_signals.db"

KNOWN_BAD_JA3 = {
    "e7d705a3286e19ea42f587b344ee6865",  # common python-requests
    "6734f37431670b3ab4292b8f60f29984",  # curl
    "b32309a26951912be7dba376398abc3b",  # Go net/http older
}

SIGNAL_TTL_SECONDS = 24 * 3600  # only score signals from the last 24h


class SignalType(Enum):
    DUPLICATE_IP = "duplicate_ip"
    RATE_LIMIT = "rate_limit"
    SUSPICIOUS_ACTIVITY = "suspicious_activity"
    RAPID_ACCOUNT_CREATION = "rapid_account_creation"
    DEVICE_FINGERPRINT = "device_fingerprint"
    PROXY_IP = "proxy_ip"
    IP_ROTATION = "ip_rotation"
    TIMING_ANOMALY = "timing_anomaly"
    SYNCHRONIZED_BEHAVIOR = "synchronized_behavior"
    CROSS_DEVICE = "cross_device"
    TLS_FINGERPRINT = "tls_fingerprint"
    UNKNOWN = "unknown"


class RecoveryAction(Enum):
    PAUSE = "pause"
    AGE = "age"
    ROTATE = "rotate"
    CHALLENGE = "challenge"
    SLOW_DOWN = "slow_down"
    NONE = "none"


@dataclass
class AccountStatus:
    account_id: str
    signals: List[Dict[str, Any]] = field(default_factory=list)
    health_score: float = 100.0
    recovery_action: Optional[str] = None
    last_checked: Optional[float] = None
    is_flagged: bool = False
    ip_addresses: List[str] = field(default_factory=list)
    fingerprints: List[str] = field(default_factory=list)
    tls_ja3s: List[str] = field(default_factory=list)
    tls_ja4s: List[str] = field(default_factory=list)
    action_count_1h: int = 0
    created_at: Optional[float] = None
    last_request_ts: Optional[float] = None
    request_intervals: List[float] = field(default_factory=list)
    proxy_hits: int = 0
    ip_changes_1h: int = 0


class BanSignalOrchestrator:
    def __init__(self, db_path: Path = DB_PATH):
        self.db_path = db_path
        self._init_db()

    def _init_db(self):
        with sqlite3.connect(self.db_path) as conn:
            conn.execute("""
                CREATE TABLE IF NOT EXISTS accounts (
                    account_id TEXT PRIMARY KEY,
                    health_score REAL DEFAULT 100.0,
                    recovery_action TEXT,
                    last_checked REAL,
                    is_flagged INTEGER DEFAULT 0,
                    action_count_1h INTEGER DEFAULT 0,
                    created_at REAL,
                    ip_addresses TEXT,
                    fingerprints TEXT,
                    tls_ja3s TEXT,
                    tls_ja4s TEXT,
                    signals TEXT,
                    last_request_ts REAL,
                    request_intervals TEXT,
                    proxy_hits INTEGER DEFAULT 0,
                    ip_changes_1h INTEGER DEFAULT 0
                )
            """)
            for col, typ in [
                ("fingerprints", "TEXT"),
                ("tls_ja3s", "TEXT"),
                ("tls_ja4s", "TEXT"),
                ("last_request_ts", "REAL"),
                ("request_intervals", "TEXT"),
                ("proxy_hits", "INTEGER DEFAULT 0"),
                ("ip_changes_1h", "INTEGER DEFAULT 0"),
            ]:
                try:
                    conn.execute(f"ALTER TABLE accounts ADD COLUMN {col} {typ}")
                except sqlite3.OperationalError:
                    pass
            conn.commit()

    def _load_account(self, account_id: str) -> AccountStatus:
        with sqlite3.connect(self.db_path) as conn:
            row = conn.execute(
                """SELECT account_id, health_score, recovery_action, last_checked,
                          is_flagged, action_count_1h, created_at, ip_addresses,
                          fingerprints, tls_ja3s, tls_ja4s, signals, last_request_ts,
                          request_intervals, proxy_hits, ip_changes_1h
                   FROM accounts WHERE account_id = ?""",
                (account_id,),
            ).fetchone()
        if not row:
            return AccountStatus(account_id=account_id, created_at=time.time())
        return AccountStatus(
            account_id=row[0],
            health_score=row[1] or 100.0,
            recovery_action=row[2],
            last_checked=row[3],
            is_flagged=bool(row[4]),
            action_count_1h=row[5] or 0,
            created_at=row[6],
            ip_addresses=json.loads(row[7] or "[]"),
            fingerprints=json.loads(row[8] or "[]"),
            tls_ja3s=json.loads(row[9] or "[]"),
            tls_ja4s=json.loads(row[10] or "[]"),
            signals=json.loads(row[11] or "[]"),
            last_request_ts=row[12],
            request_intervals=json.loads(row[13] or "[]"),
            proxy_hits=row[14] or 0,
            ip_changes_1h=row[15] or 0,
        )

    def _save_account(self, account: AccountStatus):
        with sqlite3.connect(self.db_path) as conn:
            conn.execute("""
                INSERT OR REPLACE INTO accounts
                (account_id, health_score, recovery_action, last_checked,
                 is_flagged, action_count_1h, created_at, ip_addresses,
                 fingerprints, tls_ja3s, tls_ja4s, signals, last_request_ts,
                 request_intervals, proxy_hits, ip_changes_1h)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            """, (
                account.account_id,
                account.health_score,
                account.recovery_action,
                account.last_checked,
                int(account.is_flagged),
                account.action_count_1h,
                account.created_at,
                json.dumps(account.ip_addresses[-20:]),  # keep recent only
                json.dumps(account.fingerprints[-30:]),
                json.dumps(account.tls_ja3s[-20:]),
                json.dumps(account.tls_ja4s[-20:]),
                json.dumps(account.signals),
                account.last_request_ts,
                json.dumps(account.request_intervals[-20:]),
                account.proxy_hits,
                account.ip_changes_1h,
            ))
            conn.commit()

    def _accounts_sharing_fingerprint(self, fingerprint: str, exclude_id: str) -> int:
        if not fingerprint:
            return 0
        with sqlite3.connect(self.db_path) as conn:
            rows = conn.execute(
                "SELECT fingerprints FROM accounts WHERE account_id != ?",
                (exclude_id,),
            ).fetchall()
        return sum(1 for (fps_json,) in rows if fingerprint in json.loads(fps_json or "[]"))

    def _generate_fingerprint(self, account_id: str, context: Dict) -> str:
        base = (context.get("user_agent") or "") + (context.get("ip") or "") + account_id
        return f"fp_{abs(hash(base)) % 10**12:012d}"

    def _expire_old_signals(self, account: AccountStatus, now: float):
        cutoff = now - SIGNAL_TTL_SECONDS
        account.signals = [s for s in account.signals if s.get("detected_at", 0) >= cutoff]

    def detect_signals(self, account_ids: List[str], context: Optional[Dict] = None) -> Dict:
        context = context or {}
        now = time.time()
        results = []
        adjustments = []

        for account_id in account_ids:
            account = self._load_account(account_id)
            self._expire_old_signals(account, now)

            new_signals = []

            # Fingerprint
            fp = context.get("fingerprint") or context.get("device_fingerprint")
            if not fp:
                fp = self._generate_fingerprint(account_id, context)
                new_signals.append({
                    "type": SignalType.DEVICE_FINGERPRINT.value,
                    "severity": "low",
                    "detected_at": now,
                    "detail": "No fingerprint supplied; generated one for tracking",
                })
            if fp not in account.fingerprints:
                account.fingerprints.append(fp)

            shared = max(
                self._accounts_sharing_fingerprint(fp, account_id),
                context.get("accounts_with_fingerprint", 0),
            )
            if shared >= 2:
                new_signals.append({
                    "type": SignalType.DEVICE_FINGERPRINT.value,
                    "severity": "high" if shared >= 4 else "medium",
                    "detected_at": now,
                    "detail": f"Fingerprint reused across {shared + 1} accounts",
                })

            # TLS
            ja3 = context.get("tls_ja3") or context.get("ja3")
            ja4 = context.get("tls_ja4") or context.get("ja4")
            claimed_ua = (context.get("user_agent") or "").lower()

            if ja3:
                if ja3 not in account.tls_ja3s:
                    account.tls_ja3s.append(ja3)
                if ja3 in KNOWN_BAD_JA3:
                    new_signals.append({
                        "type": SignalType.TLS_FINGERPRINT.value,
                        "severity": "high",
                        "detected_at": now,
                        "detail": f"Known automation JA3: {ja3}",
                    })
                if "chrome" in claimed_ua and ja3 in KNOWN_BAD_JA3:
                    new_signals.append({
                        "type": SignalType.TLS_FINGERPRINT.value,
                        "severity": "high",
                        "detected_at": now,
                        "detail": "User-Agent claims Chrome but JA3 matches non-browser library",
                    })
                if len(account.tls_ja3s) >= 3 and len(set(account.tls_ja3s[-3:])) >= 3:
                    new_signals.append({
                        "type": SignalType.TLS_FINGERPRINT.value,
                        "severity": "medium",
                        "detected_at": now,
                        "detail": "Rapid JA3 rotation on same account",
                    })

            if ja4 and ja4 not in account.tls_ja4s:
                account.tls_ja4s.append(ja4)

            # IP / proxy / rotation
            ip = context.get("ip")
            if ip and ip not in account.ip_addresses:
                account.ip_addresses.append(ip)
                account.ip_changes_1h += 1

            accounts_from_ip = context.get("accounts_from_ip", 1)
            if accounts_from_ip >= 5:
                new_signals.append({
                    "type": SignalType.DUPLICATE_IP.value,
                    "severity": "high" if accounts_from_ip >= 10 else "medium",
                    "detected_at": now,
                    "detail": f"{accounts_from_ip} accounts from same IP",
                })

            is_proxy = context.get("is_proxy", False)
            ip_risk = context.get("ip_risk_score", 0)
            if is_proxy or ip_risk >= 70:
                account.proxy_hits += 1
                new_signals.append({
                    "type": SignalType.PROXY_IP.value,
                    "severity": "high" if ip_risk >= 85 or is_proxy else "medium",
                    "detected_at": now,
                    "detail": f"Proxy/high-risk IP (risk={ip_risk}, proxy={is_proxy})",
                })

            if account.ip_changes_1h >= 5:
                new_signals.append({
                    "type": SignalType.IP_ROTATION.value,
                    "severity": "high" if account.ip_changes_1h >= 10 else "medium",
                    "detected_at": now,
                    "detail": f"{account.ip_changes_1h} distinct IPs in recent window",
                })

            # Rate
            action_count = context.get("action_count_1h", account.action_count_1h)
            account.action_count_1h = action_count
            if action_count > 100:
                new_signals.append({
                    "type": SignalType.RATE_LIMIT.value,
                    "severity": "high" if action_count > 300 else "medium",
                    "detected_at": now,
                    "detail": f"{action_count} actions in last hour",
                })

            # Timing
            if account.last_request_ts is not None:
                interval = now - account.last_request_ts
                account.request_intervals.append(interval)
                account.request_intervals = account.request_intervals[-20:]
                if len(account.request_intervals) >= 5:
                    recent = account.request_intervals[-5:]
                    avg = sum(recent) / len(recent)
                    variance = sum((x - avg) ** 2 for x in recent) / len(recent)
                    if variance < 0.08 and 0.4 < avg < 40:
                        new_signals.append({
                            "type": SignalType.TIMING_ANOMALY.value,
                            "severity": "medium",
                            "detected_at": now,
                            "detail": f"Regular timing (avg={avg:.2f}s, var={variance:.4f})",
                        })
                    peer_intervals = context.get("peer_intervals") or []
                    if peer_intervals and abs(avg - (sum(peer_intervals) / len(peer_intervals))) < 0.3:
                        new_signals.append({
                            "type": SignalType.SYNCHRONIZED_BEHAVIOR.value,
                            "severity": "high",
                            "detected_at": now,
                            "detail": "Request timing synchronized with other accounts",
                        })
            account.last_request_ts = now

            # Cross-device
            device_count = len(set(account.fingerprints))
            if device_count >= 4:
                new_signals.append({
                    "type": SignalType.CROSS_DEVICE.value,
                    "severity": "medium" if device_count < 7 else "high",
                    "detected_at": now,
                    "detail": f"Account seen on {device_count} distinct fingerprints",
                })

            # Apply new signals
            account.signals.extend(new_signals)
            account.is_flagged = bool(new_signals) or any(
                s.get("severity") in ("medium", "high") for s in account.signals
            )

            # Score only recent signals
            score = 100.0
            for sig in account.signals:
                sev = sig.get("severity")
                score -= 35 if sev == "high" else 18 if sev == "medium" else 6
            account.health_score = max(0.0, min(100.0, score))
            account.last_checked = now

            # Recovery
            if account.health_score < 25:
                account.recovery_action = RecoveryAction.ROTATE.value
            elif account.health_score < 40:
                account.recovery_action = RecoveryAction.PAUSE.value
            elif account.health_score < 55:
                account.recovery_action = RecoveryAction.SLOW_DOWN.value
            elif account.health_score < 70:
                account.recovery_action = RecoveryAction.CHALLENGE.value
            elif account.health_score < 85:
                account.recovery_action = RecoveryAction.AGE.value
            else:
                account.recovery_action = None

            if account.is_flagged or account.recovery_action:
                adjustments.append({
                    "account_id": account_id,
                    "suggested_delay_ms": 800 + random.randint(0, 1200) if account.recovery_action in ("slow_down", "pause", "challenge") else 0,
                    "force_new_fingerprint": account.recovery_action == "rotate",
                    "prefer_residential": any(s["type"] in ("proxy_ip", "ip_rotation") for s in new_signals),
                    "add_jitter": any(s["type"] in ("timing_anomaly", "synchronized_behavior") for s in new_signals),
                    "tls_mismatch": any(s["type"] == "tls_fingerprint" for s in new_signals),
                })

            self._save_account(account)

            results.append({
                "account_id": account_id,
                "signals_detected": len(new_signals) > 0,
                "new_signals": new_signals,
                "health_score": round(account.health_score, 2),
                "recovery_action": account.recovery_action,
                "is_flagged": account.is_flagged,
                "total_signals": len(account.signals),
                "device_count": device_count,
                "fingerprint_used": fp,
                "tls_ja3": ja3,
                "tls_ja4": ja4,
            })

        return {"results": results, "adjustments": adjustments}


def main():
    orch = BanSignalOrchestrator()
    args = sys.argv[1:]
    context = {}
    account_ids = args

    if args and args[-1].startswith("{"):
        try:
            context = json.loads(args[-1])
            account_ids = args[:-1]
        except json.JSONDecodeError:
            pass

    if not account_ids:
        account_ids = ["demo-account"]

    payload = orch.detect_signals(account_ids, context)
    results = payload["results"]
    avg = sum(r["health_score"] for r in results) / len(results) if results else 100.0
    print(f"health_score: {avg:.2f}")
    print(json.dumps(payload))


if __name__ == "__main__":
    main()
