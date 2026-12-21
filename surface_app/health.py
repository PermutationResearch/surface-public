"""Read the existing local health monitor. Never generate signals or mutate accounts."""
import os
from pathlib import Path
import sqlite3
import time


def snapshot():
    source = os.getenv('SURFACE_HEALTH_DB')
    if not source:
        return dict(state='disabled')
    uri = Path(source).resolve().as_uri()+'?mode=ro'
    try:
        db = sqlite3.connect(uri,uri=True,timeout=.3)
        try:
            row = db.execute("""
                SELECT COUNT(*), COALESCE(SUM(CASE WHEN is_flagged THEN 1 ELSE 0 END),0),
                  COUNT(CASE WHEN last_checked>=? AND health_score BETWEEN 0 AND 100 THEN 1 END),
                  AVG(CASE WHEN last_checked>=? AND health_score BETWEEN 0 AND 100 THEN health_score END)
                FROM accounts
                """,(time.time()-86400,)*2).fetchone()
        finally:
            db.close()
    except sqlite3.Error:
        return dict(state='unavailable')
    total,flagged,recent,score = row
    return dict(state='ready',total=total,flagged=flagged,recent=recent,
                score=round(score,1) if score is not None else None)
