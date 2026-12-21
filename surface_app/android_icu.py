"""android.icu.text.DateIntervalFormat for the session's en-US locale and UTC time zone.

Patterns are CLDR's English interval formats (ICU 60, Android 9). A skeleton outside the table is refused
rather than guessed.
"""
from datetime import datetime, timezone

from .native import Widget

FORMAT = 'Landroid/icu/text/DateIntervalFormat;'
INTERVAL = 'Landroid/icu/util/DateInterval;'
ZONE = 'Landroid/icu/util/TimeZone;'
FORMATTED = 'Landroid/icu/text/DateIntervalFormat$FormattedDateInterval;'
SESSION_ZONE = 'UTC'
MONTHS = 'Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec'.split()
DAYS = 'Mon Tue Wed Thu Fri Sat Sun'.split()
DASH = ' \u2013 '
# skeleton: (single-date pattern, {greatest differing field: interval pattern}); '|' splits the two dates.
SKELETONS = {
    'MMMd':('MMM d',{'d':'MMM d|d','M':'MMM d|MMM d'}),
    'yMMMd':('MMM d, y',{'d':'MMM d|d, y','M':'MMM d|MMM d, y','y':'MMM d, y|MMM d, y'}),
    'MMMEd':('E, MMM d',{'d':'E, MMM d|E, MMM d','M':'E, MMM d|E, MMM d'}),
    'yMMMEd':('E, MMM d, y',{'d':'E, MMM d|E, MMM d, y','M':'E, MMM d|E, MMM d, y','y':'E, MMM d, y|E, MMM d, y'}),
    'yMMM':('MMM y',{'M':'MMM|MMM y','y':'MMM y|MMM y'}),
    'MMM':('MMM',{'M':'MMM|MMM'}),
    'Md':('M/d',{'d':'M/d|M/d','M':'M/d|M/d'}),
    'yMd':('M/d/y',{'d':'M/d/y|M/d/y','M':'M/d/y|M/d/y','y':'M/d/y|M/d/y'}),
    'd':('d',{'d':'d|d'}),
    'y':('y',{'y':'y|y'}),
    'hm':('h:mm a',{'a':'h:mm a|h:mm a','h':'h:mm|h:mm a','m':'h:mm|h:mm a'}),
    'Hm':('HH:mm',{'H':'HH:mm|HH:mm','m':'HH:mm|HH:mm'}),
}
# A skeleton without a year that spans two years is shown with its year added, as ICU does.
WITH_YEAR = {'MMMd':'yMMMd','MMMEd':'yMMMEd','MMM':'yMMM','Md':'yMd','d':'yMMMd'}


def render(moment, pattern):
    tokens = {'MMM':MONTHS[moment.month-1],'M':str(moment.month),'d':str(moment.day),'y':str(moment.year),
              'E':DAYS[moment.weekday()],'HH':f'{moment.hour:02d}','h':str(moment.hour%12 or 12),
              'mm':f'{moment.minute:02d}','a':'AM' if moment.hour<12 else 'PM'}
    out,i = '',0
    while i<len(pattern):
        for token in ('MMM','HH','mm','M','d','y','E','h','a'):
            if pattern.startswith(token,i):
                out += tokens[token]
                i += len(token)
                break
        else:
            out += pattern[i]
            i += 1
    return out


def differing(start, end, skeleton):
    """The greatest calendar field in which the two moments differ, among those the skeleton shows."""
    if start.year!=end.year:
        return 'y'
    if start.month!=end.month:
        return 'M'
    if start.day!=end.day:
        return 'd'
    if 'h' in skeleton and (start.hour<12)!=(end.hour<12):
        return 'a'
    if start.hour!=end.hour:
        return 'H' if 'H' in skeleton else 'h'
    if start.minute!=end.minute:
        return 'm'
    return None


def zone_info(name):
    from zoneinfo import ZoneInfo, ZoneInfoNotFoundError
    try:
        return ZoneInfo(name)
    except (ZoneInfoNotFoundError,ValueError):
        return timezone.utc  # ICU's unknown zone, Etc/Unknown, behaves as GMT.


def format_interval(skeleton, start_ms, end_ms, zone=SESSION_ZONE):
    start,end = (datetime.fromtimestamp(ms/1000,zone_info(zone)) for ms in (start_ms,end_ms))
    field = differing(start,end,skeleton)
    if field=='y' and skeleton in WITH_YEAR:
        skeleton = WITH_YEAR[skeleton]
    single,patterns = SKELETONS[skeleton]
    if field in ('y','M','d') and field not in patterns:
        # A date skeleton shows the dates when a coarser field than it lists differs (MMMd across months).
        field = next((f for f in ('d','M','y') if f in patterns),None)
    if field is None or field not in patterns:
        return render(start,single)  # Equal in every field the skeleton shows: one date.
    first,second = patterns[field].split('|')
    return render(start,first)+DASH+render(end,second)


def invoke(vm, owner, name, args):
    obj = args[0] if args else None
    if owner==FORMAT and name=='getInstance':
        skeleton = args[0]
        if skeleton not in SKELETONS:
            raise ValueError('Unsupported DateIntervalFormat skeleton '+str(skeleton))
        given = next((v for v in args[1:] if isinstance(v,Widget) and v.kind==ZONE),None)
        return Widget(FORMAT,fields={'skeleton':skeleton,'zone':given.fields['id'] if given else SESSION_ZONE})
    if owner==ZONE and name in ('getTimeZone','getDefault','getFrozenTimeZone'):
        ident = args[0] if name!='getDefault' and isinstance(args[0],str) else SESSION_ZONE
        if zone_info(ident) is timezone.utc and ident not in ('UTC','GMT','Etc/UTC','Etc/GMT'):
            ident = 'Etc/Unknown'
        return Widget(ZONE,fields={'id':ident})
    if owner==ZONE and isinstance(obj,Widget) and name=='getID':
        return obj.fields['id']
    if owner==FORMAT and isinstance(obj,Widget) and name in ('setTimeZone','getTimeZone'):
        if name=='getTimeZone':
            return Widget(ZONE,fields={'id':obj.fields['zone']})
        obj.fields['zone'] = args[1].fields['id']
        return None
    if owner==INTERVAL and isinstance(obj,Widget):
        if name=='<init>':
            obj.fields.update(start=args[1],end=args[3] if len(args)>4 else args[2])  # Two long arguments.
            return None
        if name in ('getFromDate','getToDate'):
            return obj.fields['start' if name=='getFromDate' else 'end']
    if owner==FORMAT and name in ('format','formatToValue') and isinstance(obj,Widget) and len(args)==3 and all(
            isinstance(v,Widget) and 'date' in v.fields for v in args[1:3]):
        # Two Calendars: the interval between their moments.
        start,end = (int(v.fields['date'].timestamp()*1000) for v in args[1:3])
        text = format_interval(obj.fields['skeleton'],start,end,obj.fields['zone'])
        return Widget(FORMATTED,text) if name=='formatToValue' else text
    if owner==FORMAT and name=='formatToValue' and isinstance(obj,Widget) and isinstance(args[1],Widget) and args[1].kind==INTERVAL:
        return Widget(FORMATTED,format_interval(obj.fields['skeleton'],args[1].fields['start'],args[1].fields['end'],
                                                obj.fields['zone']))
    if owner in (FORMATTED,'Landroid/icu/text/FormattedValue;','Ljava/lang/CharSequence;') and isinstance(obj,Widget) and obj.kind==FORMATTED:
        if name=='toString':
            return obj.text
        if name=='length':
            return len(obj.text)
        if name=='charAt':
            return obj.text[args[1]]
        if name=='subSequence':
            return obj.text[args[1]:args[2]]
    if owner==FORMAT and name=='format' and isinstance(obj,Widget) and isinstance(args[1],Widget) and args[1].kind==INTERVAL:
        text = format_interval(obj.fields['skeleton'],args[1].fields['start'],args[1].fields['end'],obj.fields['zone'])
        if len(args)>2 and isinstance(args[2],Widget):
            args[2].text += text  # format(DateInterval, StringBuffer, FieldPosition) appends and returns the buffer.
            return args[2]
        return text
    return NotImplemented
