"""Bounded UTC guest date and calendar operations."""
import re
from calendar import monthrange
from datetime import datetime, timedelta, timezone

from .native import Widget


EPOCH = datetime(1970,1,1,tzinfo=timezone.utc)
FIELDS = {1:'year',2:'month',5:'day',11:'hour',12:'minute',13:'second',14:'microsecond'}
DERIVED = {0:lambda d:1,
           6:lambda d:d.timetuple().tm_yday,7:lambda d:d.isoweekday()%7+1,8:lambda d:(d.day-1)//7+1,
           9:lambda d:int(d.hour>=12),10:lambda d:d.hour%12,15:lambda d:0,16:lambda d:0}
MONTHS = ['January','February','March','April','May','June','July','August','September','October','November',
          'December']
WEEKDAYS = ['Sunday','Monday','Tuesday','Wednesday','Thursday','Friday','Saturday']
FORMATS = {'HH:mm':'%H:%M','dd/MM/yyyy':'%d/%m/%Y','yyyy-MM-dd':'%Y-%m-%d',
           'yyyy-MM-dd HH:mm:ss':'%Y-%m-%d %H:%M:%S','HH:mm:ss':'%H:%M:%S'}


LETTERS = {'yyyy':'%Y','yy':'%y','y':'%Y','MMMM':'%B','MMM':'%b','MM':'%m','dd':'%d','HH':'%H','hh':'%I',
           'mm':'%M','ss':'%S','a':'%p','EEEE':'%A','EEE':'%a','EE':'%a','E':'%a','Z':'%z','z':'%Z',
           'zzz':'%Z','zzzz':'%Z','ZZ':'%z','ZZZ':'%z','XXX':'%z','XX':'%z','X':'%z','M':'%-m','d':'%-d',
           'H':'%-H','h':'%-I','m':'%-M','s':'%-S','D':'%j','w':'%W','u':'%u','LLLL':'%B','LLL':'%b','L':'%-m',
           'aa':'%p','k':'%-H','kk':'%H','K':'%-I','KK':'%I','yyy':'%Y'}


MILLIS = '\ue000S{}\ue000'  # A private-use marker strftime passes through.
MILLIS_PATTERN = '\ue000S([0-9]+)\ue000'


def java_strftime(moment, pattern):
    millis = moment.microsecond//1000
    text = moment.strftime(pattern)
    return re.sub(MILLIS_PATTERN,lambda m:str(millis).zfill(int(m.group(1))),text)


def strftime_pattern(pattern):
    """Translate the common SimpleDateFormat letters. Text in single quotes is literal."""
    if not isinstance(pattern,str) or len(pattern)>64:
        raise ValueError('Unsupported Java date pattern')
    out,i = '',0
    while i<len(pattern):
        ch = pattern[i]
        if ch=="'":
            # Quoted text is literal; a doubled quote stands for one quote, inside or outside.
            if pattern[i+1:i+2]=="'":
                out,i = out+"'",i+2
                continue
            i += 1
            while pattern[i:i+1]!="'" or pattern[i+1:i+2]=="'":
                if i>=len(pattern):
                    raise ValueError('Unsupported Java date pattern')
                step = 2 if pattern[i]=="'" else 1
                out += '%%' if pattern[i]=='%' else pattern[i]
                i += step
            i += 1
        elif ch.isalpha():
            rest = pattern[i:]
            run = len(rest)-len(rest.lstrip(ch))
            if ch=='S':
                out += MILLIS.format(run)  # Milliseconds, padded to the run length; strftime has no field for it.
            elif pattern[i:i+run] not in LETTERS:
                raise ValueError('Unsupported Java date pattern')
            else:
                out += LETTERS[pattern[i:i+run]]
            i += run
        else:
            out += '%%' if ch=='%' else ch
            i += 1
    return out


def java_weekday(moment):
    return moment.isoweekday()%7+1  # Calendar.SUNDAY is 1


def week_start(first_day,first,minimal):
    """The first day of week 1 for a year or month beginning on first_day."""
    lead = (java_weekday(first_day)-first)%7
    return first_day-timedelta(days=lead) if 7-lead>=minimal else first_day+timedelta(days=7-lead)


def week_of_year(moment,first=1,minimal=1):
    day = moment.replace(hour=0,minute=0,second=0,microsecond=0)
    start = week_start(day.replace(month=1,day=1),first,minimal)
    if day<start:
        start = week_start(day.replace(year=day.year-1,month=1,day=1),first,minimal)
    elif day>=week_start(day.replace(year=day.year+1,month=1,day=1),first,minimal):
        return 1
    return (day-start).days//7+1


def week_of_month(moment,first=1,minimal=1):
    day = moment.replace(hour=0,minute=0,second=0,microsecond=0)
    return (day-week_start(day.replace(day=1),first,minimal)).days//7+1


FIXED_LIMITS = {0:(0,1),1:(1,292278994),2:(0,11),7:(1,7),8:(1,5),9:(0,1),10:(0,11),11:(0,23),12:(0,59),13:(0,59),
                14:(0,999)}


def field_limit(obj,current,name,field):
    """Calendar.get{Actual,}{Maximum,Minimum} for the Gregorian calendar."""
    first,minimal = obj.fields.get('FirstDayOfWeek',1),obj.fields.get('MinimalDaysInFirstWeek',1)
    days = monthrange(current.year,current.month)[1]
    if name in ('getActualMaximum','getActualMinimum'):
        actual = {5:(1,days),6:(1,366 if monthrange(current.year,2)[1]==29 else 365),8:(1,(days+6)//7)}
        if field in actual:
            return actual[field][name=='getActualMaximum']
        if field==4:
            ends = (current.replace(day=1),current.replace(day=days))
            return week_of_month(ends[name=='getActualMaximum'],first,minimal)
        if field==3:
            if name=='getActualMinimum':
                return 1
            tail = [week_of_year(current.replace(month=12,day=d),first,minimal) for d in range(25,32)]
            return max(tail)
    general = {5:(1,28,31,1),6:(1,365,366,1),3:(1,52,53,1),4:(0,4,6,1)}
    if field in general:
        low,least,high,greatest = general[field]
        return {'getMinimum':low,'getGreatestMinimum':greatest,'getLeastMaximum':least,'getMaximum':high,
                'getActualMinimum':low,'getActualMaximum':high}[name]
    if field in FIXED_LIMITS:
        return FIXED_LIMITS[field][name in ('getActualMaximum','getMaximum','getLeastMaximum')]
    raise ValueError('Unsupported Calendar field limit')


def compose(year,month,day,hour,minute,second,micro,zone):
    """A lenient calendar: out-of-range fields carry into the next larger field, as Calendar does by default."""
    years,month = divmod(month,12)
    try:
        start = datetime(year+years,month+1,1,tzinfo=zone)
        return start+timedelta(days=day-1,hours=hour,minutes=minute,seconds=second,microseconds=micro)
    except (OverflowError,ValueError):
        raise ValueError('Unsupported Calendar date range') from None


def calendar_set(current,changes):
    """Calendar.set: replace fields by Calendar constant, then normalize."""
    values = {1:current.year,2:current.month-1,5:current.day,11:current.hour,12:current.minute,13:current.second,
              14:current.microsecond//1000}
    values.update(changes)
    return compose(values[1],values[2],values[5],values[11],values[12],values[13],values[14]*1000,current.tzinfo)


def date_call(owner,name,args):
    if name=='getInstance' and owner=='Ljava/util/Calendar;' and not isinstance(args[0] if args else 0,Widget):
        return Widget(owner,fields={'date':datetime.now(timezone.utc)})
    if owner=='Ljava/text/DateFormatSymbols;':
        if name in ('getInstance','<init>'):
            return Widget(owner) if name=='getInstance' else None  # English symbols for any locale
        symbols = {'getMonths':[*MONTHS,''],'getShortMonths':[m[:3] for m in MONTHS]+[''],
                   'getWeekdays':['',*WEEKDAYS],'getShortWeekdays':['',*(w[:3] for w in WEEKDAYS)],
                   'getAmPmStrings':['AM','PM'],'getEras':['BC','AD']}
        if name in symbols:
            return symbols[name]
    obj = args[0]
    if owner=='Ljava/util/Calendar;' and name=='<init>':
        numbers = [value for value in args[1:] if isinstance(value,int)]
        if len(numbers) in (3,5,6):
            numbers[1] += 1
            obj.fields['date'] = datetime(*numbers,tzinfo=timezone.utc)
        else:
            obj.fields['date'] = datetime.now(timezone.utc)
        return
    if owner in ('Ljava/text/SimpleDateFormat;','Ljava/text/DateFormat;'):
        if name=='<init>':
            pattern = args[1] if len(args)>1 else 'M/d/yy h:mm a'
            obj.fields['pattern'] = FORMATS[pattern] if pattern in FORMATS else strftime_pattern(
                pattern.replace('M/d/yy','MM/dd/yy').replace('h:mm','hh:mm') if len(args)==1 else pattern)
            return
        if name in ('getDateInstance','getTimeInstance','getDateTimeInstance'):
            return Widget('Ljava/text/SimpleDateFormat;',fields={'pattern':{
                'getDateInstance':'%b %d, %Y','getTimeInstance':'%I:%M:%S %p'}.get(name,'%b %d, %Y %I:%M:%S %p')})
        if name in ('setTimeZone','setLenient'):
            return
        if name=='format':
            moment = args[1].fields['date'] if isinstance(args[1],Widget) else EPOCH+timedelta(milliseconds=args[1])
            return java_strftime(moment,obj.fields['pattern'])
    if owner=='Ljava/util/Date;' and name=='<init>':
        obj.fields['date'] = (EPOCH+timedelta(milliseconds=args[1]) if len(args)>1
                              else datetime.now(timezone.utc))
        return
    if owner in ('Ljava/text/SimpleDateFormat;','Ljava/text/DateFormat;') and name=='parse':
        try:
            moment = datetime.strptime(str(args[1]).strip(),
                                       re.sub(MILLIS_PATTERN,'%f',obj.fields['pattern']).replace('%-','%'))
        except ValueError:
            from .dalvik import GuestException
            raise GuestException('Ljava/text/ParseException;','Unparseable date: "'+str(args[1])[:80]+'"') from None
        return Widget('Ljava/util/Date;',fields={'date':moment.replace(tzinfo=moment.tzinfo or timezone.utc)})
    if owner=='Ljava/util/Calendar;' and name in ('setFirstDayOfWeek','setMinimalDaysInFirstWeek','setLenient'):
        if name=='setLenient' and not args[1]:
            raise ValueError('Unsupported strict Calendar')  # Fields here always normalize leniently.
        obj.fields[name[3:]] = args[1]
        return
    if owner=='Ljava/util/Calendar;' and name in ('getFirstDayOfWeek','getMinimalDaysInFirstWeek','isLenient'):
        # US locale: weeks start on Sunday and the first week may hold a single day.
        return obj.fields.get(name[3:] if name.startswith('get') else 'Lenient',{'getFirstDayOfWeek':1}.get(name,1))
    if owner=='Ljava/util/Calendar;' and name=='getTimeZone':
        return Widget('TimeZone','UTC')  # Session calendars are UTC.
    if owner=='Ljava/util/Calendar;' and name=='setTimeZone':
        return  # Session calendars are UTC.
    if owner=='Ljava/util/Calendar;' and name=='setTime' and isinstance(args[1],Widget):
        obj.fields['date'] = args[1].fields['date']
        return
    if owner in ('Ljava/util/Date;','Ljava/util/Calendar;') and name in ('compareTo','before','after','equals'):
        other = args[1].fields.get('date') if isinstance(args[1],Widget) else None
        if other is None:
            return 0
        mine = obj.fields['date']
        return {'compareTo':(mine>other)-(mine<other),'before':int(mine<other),'after':int(mine>other),
                'equals':int(mine==other)}[name]
    if owner in ('Ljava/util/Date;','Ljava/util/Calendar;'):
        if name=='setTimeInMillis' or (owner=='Ljava/util/Date;' and name=='setTime'):
            obj.fields['date'] = EPOCH+timedelta(milliseconds=args[1])
            return
        current = obj.fields['date']
        if name=='getTime' and owner=='Ljava/util/Calendar;':
            return Widget('Ljava/util/Date;',fields={'date':current})
        if name in ('getTime','getTimeInMillis'):
            return (current-EPOCH)//timedelta(milliseconds=1)
        if name=='set' and len(args) in (4,6,7) and all(isinstance(v,int) for v in args[1:]):
            # set(year, month, date[, hourOfDay, minute[, second]])
            obj.fields['date'] = calendar_set(current,dict(zip((1,2,5,11,12,13),args[1:])))
            return
        if name in ('getActualMaximum','getActualMinimum','getMaximum','getMinimum','getLeastMaximum',
                    'getGreatestMinimum') and len(args)==2:
            return field_limit(obj,current,name,args[1])
        if name=='get' and args[1] in (3,4):
            week = week_of_year if args[1]==3 else week_of_month
            return week(current,obj.fields.get('FirstDayOfWeek',1),obj.fields.get('MinimalDaysInFirstWeek',1))
        if name=='get' and args[1] in DERIVED:
            return DERIVED[args[1]](current)
        if name in ('add','set','get') and args[1] in FIELDS:
            field = FIELDS[args[1]]
            if name=='get':
                value = getattr(current,field)
                return value//1000 if field=='microsecond' else value-int(field=='month')
            if len(args)!=3:
                raise ValueError('Unsupported Calendar overload')
            value = args[2]
            if name=='set':
                updated = calendar_set(current,{args[1]:value})
            elif field in ('year','month'):
                offset = value*12 if field=='year' else value
                years,month = divmod(current.month-1+offset,12)
                year = current.year+years
                day = min(current.day,monthrange(year,month+1)[1])
                updated = current.replace(year=year,month=month+1,day=day)
            else:
                unit = 'milliseconds' if field=='microsecond' else field+'s'
                updated = current+timedelta(**{unit:value})
            obj.fields['date'] = updated
            return
    if name=='clone' and isinstance(obj,Widget) and 'date' in obj.fields:
        return Widget(obj.kind,fields=dict(obj.fields))
    raise ValueError('Unsupported Java method '+owner+'.'+name)


# java.time localized styles for en-US, as CLDR gives them.
LOCALIZED_DATE = {'SHORT':'M/d/yy','MEDIUM':'MMM d, y','LONG':'MMMM d, y','FULL':'EEEE, MMMM d, y'}
LOCALIZED_TIME = {'SHORT':'h:mm a','MEDIUM':'h:mm:ss a'}


def moment_of(temporal):
    """A datetime for a java.time value the guest holds: LocalDate keeps 'day', the rest 'date'."""
    if isinstance(temporal,Widget):
        if 'day' in temporal.fields:
            day = temporal.fields['day']
            return datetime(day.year,day.month,day.day,tzinfo=timezone.utc)
        if isinstance(temporal.fields.get('date'),datetime):
            return temporal.fields['date']
    raise ValueError('Unsupported java.time value to format')


def date_time_formatter(name, args):
    """DateTimeFormatter: ofPattern, the localized styles, and format(temporal)."""
    if name=='ofPattern':
        return Widget('DateTimeFormatter',fields={'pattern':args[0]})
    if name in ('ofLocalizedDate','ofLocalizedTime','ofLocalizedDateTime'):
        styles = [a for a in args if isinstance(a,str)]
        date_style = styles[0] if name!='ofLocalizedTime' else None
        time_style = styles[0] if name=='ofLocalizedTime' else styles[-1] if name=='ofLocalizedDateTime' else None
        if date_style and date_style not in LOCALIZED_DATE or time_style and time_style not in LOCALIZED_TIME:
            raise ValueError('Unsupported localized java.time style')
        parts = [LOCALIZED_DATE[date_style]] if date_style else []
        if time_style:
            parts.append(LOCALIZED_TIME[time_style])
        return Widget('DateTimeFormatter',fields={'pattern':', '.join(parts)})
    obj = args[0] if args else None
    if name=='format' and isinstance(obj,Widget) and obj.kind=='DateTimeFormatter':
        return java_strftime(moment_of(args[1]),strftime_pattern(obj.fields['pattern']))
    if name in ('withLocale','withZone','withChronology','withResolverStyle') and isinstance(obj,Widget):
        return obj  # en-US in UTC is the only locale and zone the session has.
    return NotImplemented
