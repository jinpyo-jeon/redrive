import React, {useEffect, useRef, useState} from 'react';
import {createRoot} from 'react-dom/client';
import './style.css';

const post = request => window.ipc.postMessage(JSON.stringify(request));

function Reply({value, ...props}) {
  const ref = useRef(null);
  React.useLayoutEffect(() => {
    const field = ref.current;
    const fit = () => {
      field.style.height = 'auto';
      field.style.height = `${field.scrollHeight + 2}px`;
    };
    fit();
    window.addEventListener('resize', fit);
    return () => window.removeEventListener('resize', fit);
  }, [value]);
  return <textarea ref={ref} rows={1} value={value} {...props}/>;
}

function Activity({item}) {
  const date = item.activityAt ? new Date(item.activityAt * 1000) : new Date(item.repliedAt ?? NaN);
  if (!Number.isFinite(date.getTime())) return null;
  const seconds = Math.max(0, Math.floor((Date.now() - date) / 1000));
  const [scale, unit] = seconds < 60 ? [1,'s'] : seconds < 3600 ? [60,'m'] : seconds < 86400 ? [3600,'h'] : [86400,'d'];
  return <time dateTime={date.toISOString()} title={`Last activity: ${date.toLocaleString()}`}>{Math.floor(seconds / scale)}{unit} ago</time>;
}

function Recap({item}) {
  if (!item.recap) return null;
  const date = new Date(item.recapAt * 1000);
  return <p className="recap"><time title={date.toLocaleString()} dateTime={date.toISOString()}>
    {date.toLocaleString(undefined, {month:'short', day:'numeric',hour:'numeric',minute:'2-digit'})}
  </time> {item.recap}</p>;
}

function App() {
  const [offers, setOffers] = useState([]);
  const [waiting, setWaiting] = useState([]);
  const [hidden, setHidden] = useState({});
  const items = offers.filter(item => !hidden[item.id]);
  const other = [...offers.filter(item => hidden[item.id]), ...waiting];
  const [total, setTotal] = useState(null);
  const [error, setError] = useState(null);
  const [sending, setSending] = useState(null);
  const [drafts, setDrafts] = useState({});
  const pending = useRef(null);

  function dismiss(id, status = 'Dismissed') {
    setHidden(old => ({...old, [id]:status}));
  }
  const refreshing = useRef(false);
  function refresh() {
    if (pending.current || refreshing.current) return;
    refreshing.current = true;
    post({type:'refresh'});
  }
  useEffect(() => {
    window.redrive = response => {
      if (response.requestType === 'refresh') refreshing.current = false;
      if (response.items) {
        setOffers(response.items);
        setWaiting(response.waiting ?? []);
        setTotal(response.total);
        if (response.requestType === 'refresh') {
          setError(old => old?.requestType === 'refresh' ? null : old);
        }
      } else if (response.error) {
        setError(old => response.requestType === 'refresh' && old?.requestType === 'send' ? old : response);
        if (response.requestType === 'send' || (!response.requestType && pending.current)) {
          pending.current = null;
          setSending(null);
        }
      } else {
        if (response.sent) dismiss(response.sent, 'Sent');
        if (response.requestType === 'send' || response.sent) {
          pending.current = null;
          setSending(null);
        }
        setError(null);
      }
    };
    refresh();
    const timer = setInterval(refresh, 5000);
    return () => { clearInterval(timer); delete window.redrive; };
  }, []);
  const text = item => drafts[item.id] ?? item.continuation ?? item.choices?.[0] ?? '';
  function choose(item, value) {
    setDrafts(old => ({...old, [item.id]: value}));
  }
  function replyKey(e, item) {
    if (e.nativeEvent.isComposing || e.altKey || e.ctrlKey) return;
    if (e.key === 'Enter' && e.metaKey && !e.shiftKey) {
      e.preventDefault();
      if (!e.repeat) send(item);
    } else if (e.key === 'Tab' && !e.metaKey) {
      const fields = [...e.currentTarget.closest('section').querySelectorAll('textarea:enabled')];
      const next = fields[fields.indexOf(e.currentTarget) + (e.shiftKey ? -1 : 1)];
      if (next) {
        e.preventDefault();
        next.focus();
      }
    }
  }
  function send(item) {
    if (!item || pending.current || !text(item).trim()) return;
    pending.current = item.id;
    setSending(item.id);
    setError(null);
    post({type:'send', id:item.id, pid:item.pid, body:text(item)});
  }
  useEffect(() => {
    function shortcut(e) {
      if (!e.metaKey || e.altKey || e.shiftKey || e.repeat || !/^[1-9]$/.test(e.key)) return;
      e.preventDefault();
      send(items[Number(e.key)-1]);
    }
    window.addEventListener('keydown', shortcut);
    return () => window.removeEventListener('keydown', shortcut);
  });
  return <main>
    <header><div className="heading"><strong>Next steps</strong><span>{total === null ? 'Connecting…' : `${total} open sessions`}</span></div><button onClick={refresh} disabled={!!sending}>Refresh</button></header>
    {error && <aside role="alert"><span>{error.error}</span><button aria-label="Dismiss error" onClick={() => setError(null)}>×</button></aside>}
    <section>{items.map((item,index) => {
      const choices = item.choices ?? [];
      const continuation = item.continuation;
      const value = text(item);
      const status = item.hasExtension ? {pending:'Deepening…',skip:'OMP',error:'Generation failed',ready:''}[item.state] : 'Peer';
      return <article key={item.id}>
        <div className="item-head"><strong title={item.title}>{item.title}</strong><Activity item={item}/><span>{status && `${status} · `}PID {item.pid}</span></div>
        <Recap item={item}/>
        <details><summary>Last reply</summary><p>{item.summary}</p></details>
        <Reply aria-label={`Reply to ${item.title}`} value={value} disabled={sending===item.id} onFocus={()=>choose(item,value)} onChange={e=>choose(item,e.target.value)} onKeyDown={e=>replyKey(e,item)}/>
        <footer>
          {(choices.length > 1 || continuation) && <select aria-label="Suggestions" value={value === continuation || choices.includes(value) ? value : ''} onChange={e=>choose(item,e.target.value)}>
            <option value="" disabled>Edited</option>
            {continuation && <option value={continuation}>Deeper</option>}
            {choices.map((choice,i) => <option key={`${i}-${choice}`} value={choice}>Original {i+1}</option>)}
          </select>}
          {item.state === 'manual' && <button disabled={!!sending} onClick={()=>post({type:'deepen', id:item.id})}>Deepen</button>}
          <button disabled={sending===item.id} onClick={()=>dismiss(item.id)}>Dismiss</button>
          <button className="send" title="Send focused reply with ⌘Enter" disabled={!!sending || !value.trim()} onClick={()=>send(item)}>{sending===item.id ? 'Sending…' : `Send${index<9 ? ` ⌘${index+1}` : ''}`}</button>
        </footer>
      </article>;
    })}
    {other.length > 0 && <h2>Other open sessions ({other.length})</h2>}
    {other.map(item => <article key={`${item.pid}:${item.session}`}>
      <div className="item-head"><strong title={item.title}>{item.title}</strong><Activity item={item}/><span>{hidden[item.id] || item.status} · {item.pid}</span></div>
      <Recap item={item}/>
      {item.summary && <details><summary>Last reply</summary><p>{item.summary}</p></details>}
      {hidden[item.id] === 'Dismissed' && <button onClick={()=>dismiss(item.id, null)}>Restore</button>}
    </article>)}
    {total === 0 && <p className="empty">No open sessions</p>}</section>
  </main>;
}
createRoot(document.getElementById('root')).render(<App/>);
