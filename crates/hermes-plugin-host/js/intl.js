// QuickJS has no Intl. This is the part that plugins use, for English and Korean: the Gregorian calendar,
// Latin digits, the clock of this computer or UTC. Other languages get the English form.
import {missing} from './report'

let language='en',zone='UTC'
export function setLanguage(value) {language=value==='ko'?'ko':'en'}
export function setZone(value) {if(value) zone=value}

function resolve(locales) {
  const first=[].concat(locales??[])[0]
  const tag=String(first?.baseName??first??language)
  if(/^ko\b/i.test(tag)) return 'ko-KR'
  if(/^en-(GB|AU|NZ|IE|IN)\b/i.test(tag)) return 'en-GB'
  return 'en-US'
}
const korean=locale=>locale==='ko-KR'
const pad=(n,size=2)=>String(n).padStart(size,'0')

// Numbers
const WHOLE=['JPY','KRW','VND','CLP','ISK']
const MONEY={USD:'$',EUR:'€',GBP:'£',JPY:'¥',KRW:'₩',CNY:'CN¥',INR:'₹'}
const STEPS={en:[[1e12,'T'],[1e9,'B'],[1e6,'M'],[1e3,'K']],ko:[[1e12,'조'],[1e8,'억'],[1e4,'만'],[1e3,'천']]}
const UNITS={
  byte:' byte',kilobyte:' kB',megabyte:' MB',gigabyte:' GB',terabyte:' TB',percent:'%',millisecond:' ms',second:' sec',
  minute:' min',hour:' hr',day:' day',celsius:'°C',fahrenheit:'°F',kilometer:' km',meter:' m',centimeter:' cm',gram:' g',kilogram:' kg'
}
const KOREAN_UNITS={byte:'바이트',second:'초',minute:'분',hour:'시간',day:'일'}

function fixed(value,least,most) {
  if(value>=1e21) return BigInt(Math.round(value)).toString()
  let [whole,part='']=value.toFixed(Math.min(100,most)).split('.')
  while(part.length>least&&part.endsWith('0')) part=part.slice(0,-1)
  return part?whole+'.'+part:whole
}
class NumberFormat {
  constructor(locales,options) {
    const o={...options},style=o.style??'decimal'
    if(style==='currency'&&!o.currency) throw TypeError('currency')
    const digits=style==='currency'?(WHOLE.includes(o.currency.toUpperCase())?0:2):0
    let least=o.minimumFractionDigits,most=o.maximumFractionDigits
    for(const n of [least,most]) if(n!==undefined&&!(n>=0&&n<=100)) throw RangeError('fraction digits')
    this.plain=least===undefined&&most===undefined
    least??=Math.min(digits,most??digits)
    most??=Math.max(least,style==='currency'?digits:style==='percent'?0:3)
    if(least>most) throw RangeError('fraction digits')
    this.locale=resolve(locales)
    this.options={...o,style,least,most}
    this.format=this.format.bind(this)
  }
  digits(value) {
    const {least,most,maximumSignificantDigits:exact,minimumSignificantDigits:some}=this.options
    if(exact||some) return fixed(Number(value.toPrecision(exact??21)),0,20)
    return fixed(value,least,most)
  }
  format(input) {
    const o=this.options,ko=korean(this.locale)
    let value=typeof input==='bigint'?input:Number(input)
    let sign=value<0||Object.is(value,-0)&&o.signDisplay==='negative'?'-':''
    if(value<0) value=-value
    let text,tail=''
    if(typeof value==='bigint') text=value.toString()
    else if(Number.isNaN(value)) return 'NaN'
    else if(value===Infinity) text='∞'
    else {
      if(o.style==='percent') value*=100
      if(o.notation==='compact') {
        const steps=STEPS[ko?'ko':'en']
        const short=v=>this.plain?fixed(v,0,v<100&&Number(v.toFixed(1))<10?1:0):this.digits(v)
        let step=steps.findIndex(([size])=>value>=size)
        if(step>0&&Number(short(value/steps[step][0]))>=steps[step-1][0]/steps[step][0]) step--
        if(step>=0) tail=steps[step][1]
        text=short(step<0?value:value/steps[step][0])
      } else text=this.digits(value)
    }
    let [whole,part]=text.split('.')
    whole=whole.padStart(o.minimumIntegerDigits??1,'0')
    const group=o.useGrouping!==false&&o.useGrouping!=='false'&&!(o.useGrouping==='min2'&&whole.length<5)
    if(group&&/^\d+$/.test(whole)) whole=whole.replace(/\B(?=(\d{3})+$)/g,',')
    text=(part?whole+'.'+part:whole)+tail
    if(!/[1-9∞]/.test(text)&&o.signDisplay!=='negative') sign=''
    else if(o.signDisplay==='never') sign=''
    if(!sign&&(o.signDisplay==='always'||o.signDisplay==='exceptZero'&&/[1-9∞]/.test(text))) sign='+'
    if(o.style==='percent') return sign+text+'%'
    if(o.style==='currency') {
      const code=o.currency.toUpperCase()
      let mark=o.currencyDisplay==='code'?undefined:MONEY[code]
      if(ko&&mark&&o.currencyDisplay!=='narrowSymbol') mark={USD:'US$',JPY:'JP¥'}[code]??mark
      return sign+(mark??code+'\u00a0')+text
    }
    if(o.style==='unit') return sign+text+((ko?KOREAN_UNITS[o.unit]??UNITS[o.unit]?.trim():UNITS[o.unit])??' '+o.unit)
    return sign+text
  }
  formatToParts(value) {return [{type:'literal',value:this.format(value)}]}
  resolvedOptions() {
    const {least,most,...rest}=this.options
    return {locale:this.locale,numberingSystem:'latn',...rest,minimumFractionDigits:least,maximumFractionDigits:most}
  }
}

// Dates
const MONTHS=['January','February','March','April','May','June','July','August','September','October','November','December']
const DAYS=['Sunday','Monday','Tuesday','Wednesday','Thursday','Friday','Saturday']
const KOREAN_DAYS='일월화수목금토'
const DATE=['weekday','year','month','day'],TIME=['hour','minute','second','fractionalSecondDigits']
const DATE_STYLES={
  full:{weekday:'long',year:'numeric',month:'long',day:'numeric'},long:{year:'numeric',month:'long',day:'numeric'},
  medium:{year:'numeric',month:'short',day:'numeric'},short:{year:'2-digit',month:'numeric',day:'numeric'}
}
const TIME_STYLES={
  full:{hour:'numeric',minute:'2-digit',second:'2-digit',timeZoneName:'short'},
  long:{hour:'numeric',minute:'2-digit',second:'2-digit',timeZoneName:'short'},
  medium:{hour:'numeric',minute:'2-digit',second:'2-digit'},short:{hour:'numeric',minute:'2-digit'}
}
const word=(name,style)=>style==='long'?name:style==='narrow'?name[0]:name.slice(0,3)

class DateTimeFormat {
  constructor(locales,options,needs='date') {
    const o={...options}
    this.locale=resolve(locales)
    this.zone=o.timeZone??zone
    if(o.timeZone&&!/^(utc|gmt|etc\/(utc|gmt))$/i.test(o.timeZone)&&o.timeZone!==zone) {
      // Only the zone of this computer is known. A wrong hour would be worse than an error.
      missing('time zone '+o.timeZone)
      throw RangeError('unknown time zone '+o.timeZone)
    }
    this.utc=o.timeZone!==undefined&&o.timeZone!==zone||zone==='UTC'&&o.timeZone==='UTC'
    const f={...DATE_STYLES[o.dateStyle],...TIME_STYLES[o.timeStyle]}
    for(const key of [...DATE,...TIME,'timeZoneName']) if(o[key]!==undefined) f[key]=o[key]
    if(!DATE.some(k=>f[k])&&!TIME.some(k=>f[k])) {
      if(needs!=='time') Object.assign(f,{year:'numeric',month:'numeric',day:'numeric'})
      if(needs!=='date') Object.assign(f,{hour:'numeric',minute:'2-digit',second:'2-digit'})
    }
    if(o.dateStyle==='medium'&&korean(this.locale)) f.month='numeric'
    if(o.dateStyle==='short'&&this.locale==='en-GB') f.year='numeric'
    this.fields=f
    this.half=o.hour12??(o.hourCycle?/^h1/.test(o.hourCycle):this.locale!=='en-GB')
    this.at=o.dateStyle==='full'||o.dateStyle==='long'
    this.format=date=>this.formatToParts(date).map(p=>p.value).join('')
  }
  read(input) {
    const d=input===undefined?new Date():new Date(input)
    if(Number.isNaN(d.getTime())) throw RangeError('Invalid time value')
    const get=name=>d[(this.utc?'getUTC':'get')+name]()
    return {
      year:get('FullYear'),month:get('Month'),day:get('Date'),weekday:get('Day'),hour:get('Hours'),minute:get('Minutes'),
      second:get('Seconds'),ms:get('Milliseconds'),offset:this.utc?0:-d.getTimezoneOffset()
    }
  }
  date(v,out) {
    const f=this.fields,ko=korean(this.locale),british=this.locale==='en-GB'
    const year=f.year&&['year',f.year==='2-digit'?pad(v.year%100):String(v.year)]
    const day=f.day&&['day',f.day==='2-digit'||british&&f.month==='numeric'?pad(v.day):String(v.day)]
    const digits=f.month==='numeric'||f.month==='2-digit'
    const month=f.month&&['month',digits?(f.month==='2-digit'||british?pad(v.month+1):String(v.month+1)):word(MONTHS[v.month],f.month)]
    const list=(parts,gap)=>parts.filter(Boolean).forEach((p,i)=>out.push(...(i?[['literal',gap]]:[]),p))
    if(ko) {
      const spelled=!digits||!f.day&&!f.year||!f.month
      const named=spelled?[[year,'년'],[f.month&&['month',String(v.month+1)],'월'],[day,'일']]:[[year,'.'],[month,'.'],[day,'.']]
      for(const [part,mark] of named) if(part) {
        if(out.length) out.push(['literal',' '])
        out.push(part,['literal',mark])
      }
      if(f.weekday) {
        const name=KOREAN_DAYS[v.weekday],full=f.weekday==='long'
        if(!out.length) out.push(['weekday',full?name+'요일':name])
        else out.push(['literal',full?' ':' ('],['weekday',full?name+'요일':name],...(full?[]:[['literal',')']]))
      }
      return
    }
    if(f.weekday) {
      out.push(['weekday',word(DAYS[v.weekday],f.weekday)])
      if(f.year||f.month||f.day) out.push(['literal',british&&!digits?' ':', '])
    }
    if(digits) list(british?[day,month,year]:[month,day,year],'/')
    else if(british) list([day,month,year],' ')
    else {
      list([month,day],' ')
      if(year) {
        if(day) out.push(['literal',', '])
        else if(month) out.push(['literal',' '])
        out.push(year)
      }
    }
  }
  time(v,out) {
    const f=this.fields,ko=korean(this.locale),clock=[]
    if(f.hour) {
      const hour=this.half?v.hour%12||12:v.hour
      clock.push(['hour',f.hour==='2-digit'||!this.half?pad(hour):String(hour)])
    }
    if(f.minute) clock.push(['minute',f.hour||f.second||f.minute==='2-digit'?pad(v.minute):String(v.minute)])
    if(f.second) clock.push(['second',f.minute||f.second==='2-digit'?pad(v.second):String(v.second)])
    const half=f.hour&&this.half&&['dayPeriod',ko?(v.hour<12?'오전':'오후'):(v.hour<12?'AM':'PM')]
    if(half&&ko) out.push(half,['literal',' '])
    clock.forEach((p,i)=>out.push(...(i?[['literal',':']]:[]),p))
    if(f.hour&&clock.length===1&&ko) out.push(['literal','시'])
    if(f.fractionalSecondDigits) out.push(['literal','.'],['fractionalSecond',pad(v.ms,3).slice(0,f.fractionalSecondDigits)])
    if(half&&!ko) out.push(['literal',' '],half)
  }
  formatToParts(input) {
    const v=this.read(input),f=this.fields,date=[],time=[]
    if(DATE.some(k=>f[k])) this.date(v,date)
    if(TIME.some(k=>f[k])) this.time(v,time)
    const gap=korean(this.locale)?' ':this.at?' at ':', '
    const out=date.length&&time.length?[...date,['literal',gap],...time]:[...date,...time]
    if(f.timeZoneName) {
      const m=Math.abs(v.offset),hours=(v.offset<0?'-':'+')+Math.floor(m/60)+(m%60?':'+pad(m%60):'')
      out.push(['literal',' '],['timeZoneName',this.utc?'UTC':v.offset?'GMT'+hours:'GMT'])
    }
    return out.map(([type,value])=>({type,value}))
  }
  formatRange(a,b) {return this.format(a)+' – '+this.format(b)}
  resolvedOptions() {
    return {locale:this.locale,calendar:'gregory',numberingSystem:'latn',timeZone:this.zone,hour12:this.half,...this.fields}
  }
}

// Ages, plurals, lists and order
const SHORT={second:'sec.',minute:'min.',hour:'hr.',week:'wk.',month:'mo.',quarter:'qtr.',year:'yr.'}
const KOREAN={second:'초',minute:'분',hour:'시간',day:'일',week:'주',month:'개월',quarter:'분기',year:'년'}
const NAMED={
  en:{day:['yesterday','today','tomorrow'],second:[,'now'],minute:[,'this minute'],hour:[,'this hour'],
    week:['last week','this week','next week'],month:['last month','this month','next month'],year:['last year','this year','next year']},
  ko:{day:['어제','오늘','내일'],second:[,'지금'],minute:[,'현재 분'],hour:[,'현재 시간'],week:['지난주','이번 주','다음 주'],
    month:['지난달','이번 달','다음 달'],year:['작년','올해','내년']}
}
class RelativeTimeFormat {
  constructor(locales,options) {
    this.locale=resolve(locales)
    this.options={numeric:'always',style:'long',...options}
  }
  format(value,unit) {
    unit=String(unit).replace(/s$/,'')
    if(!KOREAN[unit]) throw RangeError('unit '+unit)
    const ko=korean(this.locale),past=value<0||Object.is(value,-0)
    const named=this.options.numeric==='auto'&&NAMED[ko?'ko':'en'][unit]?.[value+1]
    if(named) return named
    const n=new NumberFormat(this.locale).format(Math.abs(value))
    if(ko) return `${n}${KOREAN[unit]} ${past?'전':'후'}`
    const name=this.options.style!=='long'&&SHORT[unit]||(Math.abs(value)===1?unit:unit+'s')
    return past?`${n} ${name} ago`:`in ${n} ${name}`
  }
  resolvedOptions() {return {locale:this.locale,...this.options}}
}
class PluralRules {
  constructor(locales,options) {
    this.locale=resolve(locales)
    this.type=options?.type??'cardinal'
  }
  select(n) {
    if(korean(this.locale)) return 'other'
    if(this.type!=='ordinal') return n===1?'one':'other'
    const tens=n%100,ones=n%10
    return tens>10&&tens<14?'other':['other','one','two','few'][ones]??'other'
  }
  resolvedOptions() {return {locale:this.locale,type:this.type}}
}
class ListFormat {
  constructor(locales,options) {
    this.locale=resolve(locales)
    this.type=options?.type??'conjunction'
  }
  format(list) {
    const items=[...list],last=items.pop()
    if(!items.length) return last??''
    const ko=korean(this.locale),either=this.type==='disjunction'
    if(this.type==='unit') return [...items,last].join(ko?' ':', ')
    if(ko) return `${items.join(', ')} ${either?'또는':'및'} ${last}`
    return `${items.join(', ')}${items.length>1?',':''} ${either?'or':'and'} ${last}`
  }
}
// Letters before their case, digits as numbers when asked. Accents sort behind the plain letters.
const code=(a,b)=>a<b?-1:a>b?1:0
function compare(a,b,o) {
  const x=String(a),y=String(b),p=x.toLowerCase(),q=y.toLowerCase()
  if(o?.numeric) {
    const s=p.match(/\d+|\D+/g)??[],t=q.match(/\d+|\D+/g)??[]
    for(let i=0;i<Math.min(s.length,t.length);i++) {
      const both=/^\d/.test(s[i])&&/^\d/.test(t[i])
      const order=both?code(Number(s[i]),Number(t[i])):code(s[i],t[i])
      if(order) return order
    }
    if(s.length!==t.length) return s.length-t.length
  }
  const order=code(p,q)
  return order||o?.sensitivity==='base'||o?.sensitivity==='accent'?order:-code(x,y)
}
class Collator {
  constructor(locales,options) {
    this.locale=resolve(locales)
    this.options={...options}
    this.compare=(a,b)=>compare(a,b,this.options)
  }
  resolvedOptions() {return {locale:this.locale,...this.options}}
}
class Locale {
  constructor(tag) {
    this.baseName=String(tag)
    ;[this.language,this.region]=this.baseName.split('-')
  }
  toString() {return this.baseName}
}

// new is optional for these in every engine.
const callable=Class=>{
  Class.supportedLocalesOf=list=>[].concat(list??[]).filter(tag=>/^(en|ko)\b/i.test(tag))
  return new Proxy(Class,{apply:(_,__,args)=>new Class(...args)})
}
export function installIntl() {
  globalThis.Intl={
    NumberFormat:callable(NumberFormat),DateTimeFormat:callable(DateTimeFormat),RelativeTimeFormat:callable(RelativeTimeFormat),
    PluralRules:callable(PluralRules),ListFormat:callable(ListFormat),Collator:callable(Collator),Locale,
    getCanonicalLocales:list=>[].concat(list??[])
  }
  const put=(Class,name,value)=>Object.defineProperty(Class.prototype,name,{value,writable:true,configurable:true})
  const number=function(locales,options) {return new NumberFormat(locales,options).format(this.valueOf())}
  put(Number,'toLocaleString',number)
  put(BigInt,'toLocaleString',number)
  for(const [name,needs] of [['toLocaleString','both'],['toLocaleDateString','date'],['toLocaleTimeString','time']]) {
    put(Date,name,function(locales,options) {
      if(Number.isNaN(this.getTime())) return 'Invalid Date'
      return new DateTimeFormat(locales,complete(options,needs),needs).format(this)
    })
  }
  put(String,'localeCompare',function(other,_,options) {return compare(this,other,options)})
}
// toLocaleDateString with only a weekday option keeps to it, with only a clock option it adds the date, and so on.
function complete(options,needs) {
  const o=options??{}
  if(o.dateStyle||o.timeStyle) return o
  if(needs==='date'&&!DATE.some(k=>o[k])) return {year:'numeric',month:'numeric',day:'numeric',...o}
  if(needs==='time'&&!TIME.some(k=>o[k])) return {hour:'numeric',minute:'2-digit',second:'2-digit',...o}
  return o
}
