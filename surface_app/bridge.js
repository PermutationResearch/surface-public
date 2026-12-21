(info) => {
  // This script and the packaged app run only inside the guest profile.
  const storage = window.localStorage;
  const unsupported = new Set();
  const listeners = new Map();
  const app = { ...info, build: '0' };
  // Files are values in this guest profile. No path ever reaches the host filesystem.
  const fileKey = (directory, path) => {
    if (typeof path !== 'string' || !path || path.includes('://')) throw Error('Expected a relative file name');
    return 'file.' + JSON.stringify([directory || 'DATA',path]);
  };
  const read = key => {
    const data = storage.getItem(key);
    if (data === null) throw Error('File not found');
    return data;
  };
  const plugins = {
    Filesystem: {
      readFile: ({directory,path}) => ({data:read(fileKey(directory,path))}),
      writeFile: ({directory,path,data}) => {
        if (typeof data !== 'string') throw Error('Only string data is supported');
        storage.setItem(fileKey(directory,path),data);
        return {uri:'surface://data/'+encodeURIComponent(path)};
      },
      deleteFile: ({directory,path}) => {
        const key = fileKey(directory,path);
        read(key);
        storage.removeItem(key);
      },
      rename: ({directory,toDirectory,from,to}) => {
        const before=fileKey(directory,from), after=fileKey(toDirectory||directory,to);
        storage.setItem(after,read(before));
        if (before!==after) storage.removeItem(before);
      }
    },
    App: {
      getInfo: () => app,
      getState: () => ({ isActive: !document.hidden }),
      getLaunchUrl: () => undefined
    },
    Preferences: {
      get: ({ key }) => ({ value: storage.getItem('pref.' + key) }),
      set: ({ key, value }) => storage.setItem('pref.' + key, value),
      remove: ({ key }) => storage.removeItem('pref.' + key),
      keys: () => ({ keys: Object.keys(storage).filter(k => k.startsWith('pref.')).map(k => k.slice(5)) }),
      clear: () => plugins.Preferences.keys().keys.forEach(key => plugins.Preferences.remove({ key }))
    },
    Device: {
      getLanguageCode: () => ({ value: navigator.language.split('-')[0] }),
      getLanguageTag: () => ({ value: navigator.language }),
      getInfo: () => ({ platform: info.platform, model: 'Surface', isVirtual: true,
                        operatingSystem: info.platform, manufacturer: 'Surface' })
    },
    Network: { getStatus: () => ({ connected: false, connectionType: 'none' }) },
    ScreenOrientation: { orientation: () => ({ type: screen.orientation.type }) }
  };
  let serial = 0;
  const pluginHeaders = Object.entries(plugins).map(([name, methods]) => ({
    name, methods: [...Object.keys(methods), 'addListener', 'removeListener', 'removeAllListeners']
      .map(name => ({name, rtype: name==='addListener' ? 'callback' : 'promise'}))
  }));
  const invoke = async (plugin, method, opts = {}) => {
    if (method === 'removeListener') return listeners.delete(String(opts.callbackId));
    if (method === 'removeAllListeners') {
      for (const [id, event] of listeners) if (event.plugin === plugin) listeners.delete(id);
      return;
    }
    const service = plugins[plugin];
    if (service && Object.hasOwn(service,method)) return service[method](opts);
    unsupported.add(plugin + '.' + method);
    throw Object.assign(Error('Surface does not implement '+plugin+'.'+method),{code:'UNIMPLEMENTED'});
  };
  const callback = (plugin, method, opts, fn) => {
    const id = String(++serial);
    if (method === 'addListener') listeners.set(id,{plugin, name: opts.eventName, fn});
    else invoke(plugin,method,opts).then(v=>fn?.(v), e=>fn?.(null,e));
    return id;
  };
  const emit = (plugin,name,value) => {
    for (const evt of listeners.values()) {
      if (evt.plugin === plugin && evt.name === name) evt.fn(value);
    }
  };
  if (info.engine === 'Capacitor') {
    window.Capacitor = {
      Plugins: {}, PluginHeaders: pluginHeaders, nativePromise: invoke, nativeCallback: callback,
      getPlatform:()=>info.platform, isNativePlatform:()=>true, convertFileSrc:path=>path,
      triggerEvent:(name,target,data)=>(target==='window'?window:document).dispatchEvent(new CustomEvent(name,{detail:data}))
    };
    // Capacitor's JS client detects its platform before choosing the bridge.
    if (info.platform==='android') window.androidBridge = {};
    else window.webkit = {messageHandlers:{bridge:{}}};
  }
  window.surfaceBack = () => {
    if ([...listeners.values()].some(e=>e.plugin==='App' && e.name==='backButton'))
      emit('App','backButton',{canGoBack:history.length>2});
    else if (history.length>2) history.back();
  };
  window.surfaceMissing = () => [...unsupported].slice(-10);
  document.addEventListener('visibilitychange',()=>emit('App','appStateChange',{isActive:!document.hidden}));
}
