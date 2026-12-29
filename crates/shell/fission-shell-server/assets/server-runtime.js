  var textEncoder=new TextEncoder();
  var textDecoder=new TextDecoder();
  var bridgeInstances=[];
  var pageState=new Map();

  function safeSemantics(value){
    return typeof value==='string'&&value.length>0&&value.length<=160&&/^[A-Za-z0-9_:\/.\-]+$/.test(value);
  }

  function safeAttrName(name){
    return typeof name==='string'&&/^[A-Za-z0-9_:\.\-]+$/.test(name)&&!/^on/i.test(name);
  }

  function safeUrl(value){
    if(typeof value!=='string')return false;
    var lower=value.trimStart().toLowerCase();
    if(lower.indexOf('javascript:')===0||lower.indexOf('data:')===0||lower.indexOf('vbscript:')===0||lower.indexOf('\\')!==-1)return false;
    return lower.indexOf('/')===0&&lower.indexOf('//')!==0||lower.indexOf('https://')===0||lower.indexOf('http://')===0;
  }

  function cssEscape(value){
    if(window.CSS&&typeof window.CSS.escape==='function')return window.CSS.escape(value);
    return String(value).replace(/[^A-Za-z0-9_\-]/g,function(ch){return'\\'+ch;});
  }

  function bySemantics(semantics){
    if(!safeSemantics(semantics))return null;
    return document.querySelector('[data-fission-semantics="'+cssEscape(semantics)+'"]');
  }

  function textTarget(el){
    if(!el)return null;
    var run=el.querySelector('.fission-site-text-run');
    if(run)return run;
    var richText=el.querySelector('.fission-site-rich-text');
    if(richText)return richText;
    return el;
  }

  function setElementText(el,text){
    var target=textTarget(el);
    if(target)target.textContent=String(text==null?'':text);
  }

  function setTextBySemantics(semantics,text){
    var el=bySemantics(semantics);
    setElementText(el,text);
  }

  function getMemory(exports){
    if(exports&&exports.memory instanceof WebAssembly.Memory)return exports.memory;
    return null;
  }

  function readOutput(exports){
    var ptrFn=exports.fission_bridge_output_ptr;
    var lenFn=exports.fission_bridge_output_len;
    var memory=getMemory(exports);
    if(typeof ptrFn!=='function'||typeof lenFn!=='function'||!memory)return null;
    var ptr=ptrFn();
    var len=lenFn();
    if(!len)return null;
    var bytes=new Uint8Array(memory.buffer,ptr,len);
    var json=textDecoder.decode(bytes);
    return JSON.parse(json);
  }

  function callBridge(bridge,exportName,payload){
    var exports=bridge.exports;
    var fn=exports[exportName];
    var alloc=exports.fission_bridge_alloc;
    var dealloc=exports.fission_bridge_dealloc;
    var memory=getMemory(exports);
    if(typeof fn!=='function'||typeof alloc!=='function'||typeof dealloc!=='function'||!memory){
      throw new Error('artifact does not export the Fission browser bridge ABI');
    }
    var data=textEncoder.encode(JSON.stringify(payload||{}));
    var ptr=alloc(data.length);
    new Uint8Array(memory.buffer,ptr,data.length).set(data);
    try{
      var code=fn(ptr,data.length);
      var output=readOutput(exports);
      if(output&&!bridge.disposed)applyBridgeOutput(bridge,output);
      if(code!==0)throw new Error('artifact returned bridge error '+code);
      return output;
    }finally{
      dealloc(ptr,data.length);
    }
  }

  function dispatchBridgeEvent(bridge,payload){
    if(bridge.disposed&&payload.type!=='dispose')return null;
    if(bridge.module&&payload.now_ms===undefined)payload.now_ms=Math.floor(performance.now());
    if(bridge.worker){
      bridge.worker.postMessage({kind:'event',payload:payload});
      return null;
    }
    return callBridge(bridge,bridge.eventExport,payload);
  }

  function normalizeMessages(output){
    if(!output)return[];
    if(Array.isArray(output))return output;
    if(Array.isArray(output.messages))return output.messages;
    if(typeof output.type==='string')return[output];
    return[];
  }

  function normalizeBindings(output){
    if(output&&Array.isArray(output.bindings))return output.bindings;
    return[];
  }

  function applyBridgeOutput(bridge,output){
    var messages=normalizeMessages(output),bindings=normalizeBindings(output);
    if(!messages.length&&!bindings.length)return;
    messages.forEach(function(message){applyMessage(bridge,message);});
    bindings.forEach(function(binding){bindEvent(bridge,binding);});
    if(bridge.controller)return;
    // Widget replacements already bind their controls. No DOM scan is
    // needed for a timer, effect acknowledgement or retained text patch.
    if(bridge.kind==='island'&&!messages.some(function(m){return m.type==='dom_batch';}))return;
    if(bridge.kind!=='island')bindFissionBrowserActions(bridge);
    positionFissionFlyouts(browserActionRoot(bridge)||document);
  }

  function flyoutNode(root,nodeId){
    if(!nodeId)return null;
    var selector='[data-fission-node="'+cssEscape(nodeId)+'"]';
    if(root&&typeof root.querySelector==='function'){
      var local=root.querySelector(selector);
      if(local)return local;
    }
    return document.querySelector(selector);
  }

  function positionFlyout(flyout,root){
    if(!flyout||!flyout.style||typeof flyout.getBoundingClientRect!=='function')return;
    var anchor=flyoutNode(root,flyout.getAttribute('data-fission-flyout-anchor'));
    var content=flyoutNode(flyout,flyout.getAttribute('data-fission-flyout-content'))||flyout;
    if(!anchor||typeof anchor.getBoundingClientRect!=='function'||typeof content.getBoundingClientRect!=='function')return;
    var anchorRect=anchor.getBoundingClientRect();
    var widthPolicy=flyout.getAttribute('data-fission-flyout-width')||'Content';
    flyout.style.position='fixed';
    flyout.style.width='max-content';
    flyout.style.minWidth='0px';
    if(widthPolicy==='MatchAnchor')flyout.style.width=anchorRect.width+'px';
    else if(widthPolicy==='AtLeastAnchor')flyout.style.minWidth=anchorRect.width+'px';
    var contentRect=content.getBoundingClientRect();
    var viewportWidth=Math.max(0,document.documentElement.clientWidth||window.innerWidth||0);
    var viewportHeight=Math.max(0,document.documentElement.clientHeight||window.innerHeight||0);
    var gap=Number(flyout.getAttribute('data-fission-flyout-gap'))||0;
    var margin=8;
    var alignment=flyout.getAttribute('data-fission-flyout-alignment')||'Start';
    var left=alignment==='End'?anchorRect.right-contentRect.width:anchorRect.left;
    var below=anchorRect.bottom+gap;
    var above=anchorRect.top-gap-contentRect.height;
    var placement=flyout.getAttribute('data-fission-flyout-placement')||'Auto';
    var top=below;
    if(placement==='Above')top=above;
    else if(placement==='Auto'&&below+contentRect.height>viewportHeight-margin&&above>=margin)top=above;
    var alignmentTarget=flyoutNode(flyout,flyout.getAttribute('data-fission-flyout-alignment-target'));
    if(alignmentTarget&&typeof alignmentTarget.getBoundingClientRect==='function'){
      var targetRect=alignmentTarget.getBoundingClientRect();
      var targetCentre=(targetRect.top-contentRect.top)+targetRect.height/2;
      top=anchorRect.top+anchorRect.height/2-targetCentre;
    }
    flyout.style.left=Math.max(margin,Math.min(left,viewportWidth-contentRect.width-margin))+'px';
    flyout.style.top=Math.max(margin,Math.min(top,viewportHeight-contentRect.height-margin))+'px';
  }

  function positionFissionFlyouts(root){
    if(!root||typeof root.querySelectorAll!=='function')return;
    root.querySelectorAll('[data-fission-flyout-anchor]').forEach(function(flyout){
      positionFlyout(flyout,root);
    });
  }

  function applyMessage(bridge,message){
    if(!message||typeof message.type!=='string')return;
    if(message.type==='island_video'&&bridge.kind==='island'){
      updateIslandVideo(bridge,message);
      return;
    }
    if(message.type==='island_controller'&&bridge.kind==='island'){
      bridge.controller=true;
      bindControllerControls(bridge);
      refreshIslandObservers(bridge);
      return;
    }
    if(message.type==='island_route'&&bridge.kind==='island'){
      bindIslandRoute(bridge,message.scope);
      return;
    }
    if(message.type==='island_state'&&bridge.kind==='island'){
      subscribeState(bridge,message.keys);
      return;
    }
    if(message.type==='ready')return;
    if(message.type==='log'){
      var level=message.level||'info';
      var text=message.message||'';
      (console[level]||console.log).call(console,'[fission '+bridge.kind+' '+bridge.id+'] '+text);
      return;
    }
    if(message.type==='error'){
      console.error('[fission '+bridge.kind+' '+bridge.id+'] '+(message.message||'browser artifact error'));
      return;
    }
    if(message.type==='request'){
      handleBridgeRequest(bridge,message);
      return;
    }
    if(message.type==='island_timer'&&bridge.kind==='island'){
      clearTimeout(bridge.timer);
      if(Number.isFinite(message.delay_ms)&&message.delay_ms>=0){
        bridge.timer=setTimeout(function(){
          sendIslandLifecycle(bridge,'timer');
        },Math.min(message.delay_ms,2147483647));
      }
      return;
    }
    if(message.type==='island_events'&&bridge.kind==='island'){
      bindIslandEvents(bridge,Array.isArray(message.bindings)?message.bindings:[]);
      return;
    }
    if(message.type==='island_hosts'&&bridge.kind==='island'){
      bridge.preservedHosts=new Set((Array.isArray(message.targets)?message.targets:[]).filter(safeSemantics));
      return;
    }
    if(message.type==='navigate'){
      if(bridge.kind==='island'&&message.mode==='go'&&Number.isSafeInteger(message.delta)){
        window.history.go(message.delta);
      }else if(bridge.kind==='island'&&message.mode==='reload'){
        window.location.reload();
      }else if(message.url&&safeUrl(message.url)){
        if(bridge.kind==='island'){
          if(message.mode==='open'){
            window.open(message.url,message.target||'_blank','noopener');
            return;
          }
          if(message.mode==='full_document'||message.mode==='replace_document'){
            if(navigateInScope(bridge,message.url,message.mode==='replace_document'))return;
            if(message.mode==='replace_document')window.location.replace(message.url);
            else window.location.href=message.url;
            return;
          }
        }
        if(message.mode==='replace')window.history.replaceState({},'',message.url);
        else if(message.mode==='full_document')window.location.href=message.url;
        else window.history.pushState({},'',message.url);
      }
      return;
    }
    if(message.type==='dom_batch'&&Array.isArray(message.ops)){
      message.ops.forEach(function(op){applyDomOp(bridge,op);});
    }
  }

  function completeBridgeRequest(bridge,requestId,ok,payload,error){
    var response={
      type:'response',
      request_id:requestId,
      ok:ok,
      payload:payload==null?null:payload,
      error:error==null?null:String(error)
    };
    try{dispatchBridgeEvent(bridge,response);}catch(dispatchError){
      setTextBySemantics(bridge.statusSemantics,bridge.kind+' failed: '+dispatchError.message);
    }
  }

  function handleBridgeRequest(bridge,request){
    var requestId=request.request_id;
    if(!Number.isSafeInteger(requestId)||requestId<0)return;
    if(request.kind==='island_dom'&&bridge.kind==='island'){
      var error=null;
      try{applyIslandDomCommand(bridge,request.payload);}catch(failure){error=failure.message;}
      // Bridge calls can be synchronous. Don't re-enter Rust while applying
      // the batch that issued the command.
      queueMicrotask(function(){completeBridgeRequest(bridge,requestId,error===null,null,error);});
      return;
    }
    var clipboard=globalThis.navigator&&globalThis.navigator.clipboard;
    if(request.kind==='clipboard_write_text'){
      var text=request.payload&&typeof request.payload.text==='string'?request.payload.text:null;
      if(text===null||!clipboard||typeof clipboard.writeText!=='function'){
        completeBridgeRequest(bridge,requestId,false,null,'clipboard write is unavailable');
        return;
      }
      clipboard.writeText(text).then(function(){
        completeBridgeRequest(bridge,requestId,true,{},null);
      }).catch(function(error){
        completeBridgeRequest(bridge,requestId,false,null,error&&error.message||'clipboard write failed');
      });
      return;
    }
    if(request.kind==='clipboard_read_text'){
      if(!clipboard||typeof clipboard.readText!=='function'){
        completeBridgeRequest(bridge,requestId,false,null,'clipboard read is unavailable');
        return;
      }
      clipboard.readText().then(function(text){
        completeBridgeRequest(bridge,requestId,true,{text:text==null?null:String(text)},null);
      }).catch(function(error){
        completeBridgeRequest(bridge,requestId,false,null,error&&error.message||'clipboard read failed');
      });
      return;
    }
    completeBridgeRequest(bridge,requestId,false,null,'unsupported browser request '+String(request.kind||''));
  }

  function targetForOp(op,bridge){
    if(op&&typeof op.semantics==='string'){
      if(bridge.kind==='island'&&bridge.mount)return islandTarget(bridge,op.semantics);
      return bySemantics(op.semantics);
    }
    return null;
  }

  function applyDomOp(bridge,op){
    if(!op||typeof op.op!=='string')return;
    var el=targetForOp(op,bridge);
    switch(op.op){
      case'set_island_label':
      case'set_island_text':
        if(bridge.kind==='island'&&el&&typeof op.node==='string'){
          var deferred=bridge.deferredDomReplacements?.[op.semantics];
          if(deferred){
            (deferred.text??=new Map()).set(op.node,op);
          }else patchIslandText(bridge,el,op);
        }
        break;
      case'set_text_by_semantics': setElementText(el,op.text); break;
      case'set_attr_by_semantics': if(el&&safeAttrName(op.name)&&(!/^(href|src|xlink:href)$/i.test(op.name)||safeUrl(op.value)))el.setAttribute(op.name,String(op.value==null?'':op.value)); break;
      case'remove_attr_by_semantics': if(el&&safeAttrName(op.name))el.removeAttribute(op.name); break;
      case'add_class_by_semantics': if(el&&typeof op.class==='string')el.classList.add(op.class); break;
      case'remove_class_by_semantics': if(el&&typeof op.class==='string')el.classList.remove(op.class); break;
      case'toggle_class_by_semantics': if(el&&typeof op.class==='string')el.classList.toggle(op.class,!!op.enabled); break;
      case'set_style_var_by_semantics': if(el&&typeof op.name==='string'&&op.name.indexOf('--')===0)el.style.setProperty(op.name,String(op.value==null?'':op.value)); break;
      case'set_hidden_by_semantics': if(el)el.hidden=!!op.hidden; break;
      case'set_value_by_semantics': if(el&&'value'in el)el.value=String(op.value==null?'':op.value); break;
      case'set_checked_by_semantics': if(el&&'checked'in el)el.checked=!!op.checked; break;
      case'focus_by_semantics': if(el&&typeof el.focus==='function')el.focus(); break;
      case'blur_by_semantics': if(el&&typeof el.blur==='function')el.blur(); break;
      case'replace_children_html_by_semantics':
        if(el&&typeof op.html==='string'){
          if(bridge.deferredDomFlushScheduled||!replaceChildrenHtml(bridge,el,op.html)){
            if(!bridge.deferredDomReplacements)bridge.deferredDomReplacements=Object.create(null);
            bridge.deferredDomReplacements[op.semantics]={semantics:op.semantics,html:op.html};
          }else if(bridge.deferredDomReplacements){
            delete bridge.deferredDomReplacements[op.semantics];
          }
        }
        break;
      case'set_stylesheet': setStylesheet(bridge,op.id,op.css); break;
      case'push_history': if(safeUrl(op.url))window.history.pushState({},'',op.url); break;
      case'replace_history': if(safeUrl(op.url))window.history.replaceState({},'',op.url); break;
      case'announce': announce(op.text,op.politeness); break;
    }
  }

  function patchIslandText(bridge,root,op){
    var span=root.querySelector('[data-fission-node="'+cssEscape(op.node)+'"]');
    if(op.op==='set_island_label'&&span?.matches('button.fission-browser-action')){
      if(op.text==null)span.removeAttribute('aria-label');
      else span.setAttribute('aria-label',op.text);
      return;
    }
    if(op.op==='set_island_text'&&span?.matches('.fission-site-text,.fission-site-rich-text')){
      setElementText(span,op.text);
      return;
    }
    // External DOM changes must not leave the browser permanently behind.
    if(bridge.refreshPending)return;
    bridge.refreshPending=true;
    queueMicrotask(function(){
      bridge.refreshPending=false;
      if(!bridge.disposed&&root.isConnected)sendIslandLifecycle(bridge,'refresh');
    });
  }

  function replaceChildrenHtml(bridge,el,html){
    var range=bridge.activeRangeNode&&textControlByNode(el,bridge.activeRangeNode);
    var editor=bridge.activeNonSelectableTextNode&&textControlByNode(el,bridge.activeNonSelectableTextNode);
    if(range&&editor)return false;
    var active=range||editor;
    var template,retained;
    if(bridge.kind==='island'&&el.childNodes){
      template=document.createElement('template');
      template.innerHTML=html;
      if(active)retained=retainedControlPath(el,template.content,active);
    }
    if(active&&!retained)return false;
    var focused=captureFocusedTextControl(el);
    var menuFocus=captureMenuFocus(el);
    var islandUi=bridge.kind==='island'?captureIslandUi(el):null;
    if(template){
      reconcileIslandChildren(el,template.content,bridge,retained);
    }else{
      el.innerHTML=html;
    }
    bindFissionBrowserActions(bridge);
    if(islandUi)refreshIslandObservers(bridge);
    if(bridge.videos)refreshIslandVideos(bridge);
    if(islandUi&&active&&document.activeElement===active){
      // The control never left the DOM. A generic focus lookup can hit its
      // wrapper label first and blur the edit we just preserved.
      islandUi.focus=null;
      focused=null;
    }
    if(islandUi)restoreIslandUi(el,islandUi);
    restoreFocusedTextControl(el,focused);
    restoreMenuFocus(bridge,el,menuFocus);
    return true;
  }

  // Keep the native element (focus, media, and an in-progress touch target)
  // when the renderer has emitted the same widget again. Keys are local to
  // each parent; a result outside this mount cannot become one of its nodes.
  function islandNodeKey(node){
    return node.nodeType===1?(node.getAttribute('data-fission-node')||node.id||null):null;
  }

  function compatibleIslandNodes(current,next){
    return current.nodeType===next.nodeType&&current.nodeName===next.nodeName&&
      islandNodeKey(current)===islandNodeKey(next)&&
      !(current.nodeName==='INPUT'&&current.type!==next.type);
  }

  // Check the whole path before mutating anything. A label shares the input's
  // key, so start at the actual control and walk up to the replacement root.
  function retainedControlPath(root,next,control){
    var fresh=textControlByNode(next,control.getAttribute('data-fission-node'));
    var path=null;
    while(control!==root&&fresh&&fresh!==next){
      if(!compatibleIslandNodes(control,fresh))return null;
      path={current:control,fresh:fresh,child:path};
      control=control.parentNode;
      fresh=fresh.parentNode;
    }
    return control===root&&fresh===next?path:null;
  }

  function reconcileIslandChildren(parent,next,bridge,retained){
    var before=Array.from(parent.childNodes);
    var keyed=new Map(before.map(function(node){return [islandNodeKey(node),node];}).filter(function(pair){return pair[0];}));
    var kept=new Set();
    var cursor=parent.firstChild;
    Array.from(next.childNodes).forEach(function(fresh){
      var key=islandNodeKey(fresh);
      var anchor=retained&&retained.fresh===fresh?retained:null;
      var old=anchor?anchor.current:key?keyed.get(key):cursor;
      if(!anchor&&retained&&old===retained.current)old=null;
      if(old&&!kept.has(old)&&compatibleIslandNodes(old,fresh)){
        reconcileIslandNode(old,fresh,bridge,anchor);
        // Even moving an ancestor with insertBefore can end native editing.
        // Move or remove the other siblings around this anchor instead.
        if(!anchor&&old!==cursor)parent.insertBefore(old,cursor);
        cursor=old.nextSibling;
        kept.add(old);
      }else{
        parent.insertBefore(fresh.cloneNode(true),cursor);
      }
    });
    before.forEach(function(node){
      if(kept.has(node))return;
      disposeProviderHosts(node,bridge);
      node.remove();
    });
  }

  function isProviderHost(node,bridge){
    return node.nodeType===1&&bridge.preservedHosts?.has(node.getAttribute('data-fission-semantics'));
  }

  function disposeProviderHosts(node,bridge){
    if(!bridge.preservedHosts||node.nodeType!==1)return;
    var descendants=Array.from(node.querySelectorAll('[data-fission-semantics]'));
    descendants.unshift(node);
    descendants.filter(function(child){return isProviderHost(child,bridge);}).forEach(function(host){
      host.dispatchEvent(new CustomEvent('fission:host-dispose',{bubbles:true}));
    });
  }

  function reconcileIslandNode(old,next,bridge,retained){
    if(old.nodeType!==1){
      if(old.nodeValue!==next.nodeValue)old.nodeValue=next.nodeValue;
      return;
    }
    if(isProviderHost(old,bridge)&&isProviderHost(next,bridge))return;
    var preserveDialog=old.tagName==='DIALOG'&&old.open;
    var preserveValue=retained&&!retained.child;
    Array.from(old.attributes).forEach(function(attr){
      if(preserveValue&&attr.name==='value')return;
      if(!next.hasAttribute(attr.name)&&!(preserveDialog&&attr.name==='open')){
        old.removeAttribute(attr.name);
      }
    });
    Array.from(next.attributes).forEach(function(attr){
      if(preserveValue&&attr.name==='value')return;
      if(old.getAttribute(attr.name)!==attr.value)old.setAttribute(attr.name,attr.value);
    });
    if(preserveValue)return;
    reconcileIslandChildren(old,next,bridge,retained?.child);
    if(old.matches('[data-fission-browser-text-action="true"]')&&!old.__fissionBrowserComposing&&old.value!==next.value){
      old.value=next.value;
    }
    if(old.matches('input[type="checkbox"],input[type="radio"]'))old.checked=next.checked;
  }

  function islandTarget(bridge,name){
    var root=bridge.mount||browserActionRoot(bridge);
    if(!root||!safeSemantics(name))return null;
    // Match the root lookup used for hydration. Anchored sections use the
    // public id for mounting but carry a distinct site-section:* semantic.
    if(root.id===name||root.getAttribute('data-fission-semantics')===name)return root;
    return root.querySelector('[data-fission-semantics="'+cssEscape(name)+'"]');
  }

  function browserLocation(){
    var url=new URL(window.location.href);
    return {pathname:url.pathname,search:url.search||null,hash:url.hash||null,href:url.href,
      host:url.host,hostname:url.hostname,origin:url.origin,protocol:url.protocol,port:url.port||null};
  }

  function matchesScope(scope,path){
    return Boolean(scope)&&(scope==='/'||path===scope||path.startsWith(scope+'/'));
  }

  function notifyIslandRoutes(){
    var location=browserLocation();
    bridgeInstances.slice().forEach(function(bridge){
      if(!matchesScope(bridge.routeScope,location.pathname)||bridge.lastHref===location.href)return;
      bridge.lastHref=location.href;
      queueMicrotask(function(){
        if(bridge.disposed||bridge.lastHref!==location.href)return;
        try{dispatchBridgeEvent(bridge,{type:'route',location:location,sequence:++bridge.sequence});}
        catch(error){setTextBySemantics(bridge.statusSemantics,'Island failed: '+error.message);}
      });
    });
  }

  function navigateInScope(bridge,href,replace){
    if(!bridge.routeScope||bridge.disposed)return false;
    var next;
    try{next=new URL(href,window.location.href);}catch(_){return false;}
    var here=new URL(window.location.href);
    if(next.origin!==here.origin||next.username||next.password||
        !matchesScope(bridge.routeScope,here.pathname)||!matchesScope(bridge.routeScope,next.pathname))return false;
    if(here.href!==next.href){
      window.history[replace?'replaceState':'pushState'](replace?window.history.state:null,'',next.href);
      notifyIslandRoutes();
    }
    return true;
  }

  function listenOn(bridge,element,type,handler,options){
    var settings=typeof options==='boolean'?{capture:options}:options;
    element.addEventListener(type,handler,{...settings,signal:bridge.listeners?.signal});
  }

  // A reattached element must be able to bind to a different island
  // instance. Don't leave permanent flags on DOM nodes after disposal.
  function firstBinding(bridge,element,key){
    var nodes=bridge.boundNodes??=new WeakMap();
    var bound=nodes.get(element);
    if(!bound){bound=new Set();nodes.set(element,bound);}
    if(bound.has(key))return false;
    bound.add(key);
    return true;
  }

  function bindIslandRoute(bridge,prefix){
    if(bridge.routeScope||!bridge.mount||typeof prefix!=='string'||!prefix.startsWith('/')||
       prefix.startsWith('//')||/[?#\\]/.test(prefix))return;
    bridge.routeScope=prefix.replace(/\/+$/,'')||'/';
    bridge.lastHref=window.location.href;
    listenOn(bridge,bridge.mount,'click',function(event){
      if(event.defaultPrevented||event.button!==0||event.ctrlKey||event.metaKey||event.shiftKey||event.altKey)return;
      var link=event.target.closest('a[href]');
      if(!link||!bridge.mount.contains(link)||link.hasAttribute('download')||link.hasAttribute('data-fission-reload')||
         (link.target&&link.target!=='_self')||link.getAttribute('href').startsWith('#'))return;
      if(navigateInScope(bridge,link.href,false))event.preventDefault();
    });
  }

  // Keep the JSON opaque: each WASM subscriber decodes its own typed value.
  // A microtask avoids re-entering the publisher and coalesces a burst of writes.
  function queueState(bridge,key){
    if(!bridge.stateKeys?.has(key)||bridge.pendingState.has(key))return;
    bridge.pendingState.add(key);
    queueMicrotask(function(){
      bridge.pendingState.delete(key);
      if(bridge.disposed||!bridge.stateKeys.has(key))return;
      try{
        dispatchBridgeEvent(bridge,{type:'shared_state',key:key,value:pageState.get(key),sequence:++bridge.sequence});
      }catch(error){setTextBySemantics(bridge.statusSemantics,'Island failed: '+error.message);}
    });
  }

  function subscribeState(bridge,keys){
    if(bridge.stateKeys)return;
    bridge.stateKeys=new Set(keys.filter(safeSemantics));
    bridge.pendingState=new Set();
    bridge.stateKeys.forEach(function(key){if(pageState.has(key))queueState(bridge,key);});
  }

  function applyIslandDomCommand(bridge,command){
    if(!command||typeof command.op!=='string')throw new Error('invalid island DOM command');
    if(command.op==='shared_state'){
      if(!safeSemantics(command.key)||(command.value!==null&&typeof command.value!=='string')){
        throw new Error('invalid shared island state');
      }
      if(pageState.get(command.key)!==command.value){
        pageState.set(command.key,command.value);
        bridgeInstances.forEach(function(other){queueState(other,command.key);});
      }
      return;
    }
    if(command.op==='history'){
      var next=new URL(command.url,window.location.href);
      if(next.origin!==window.location.origin||next.pathname!==window.location.pathname){
        throw new Error('island history command must stay in the current document');
      }
      if(next.href!==window.location.href){
        window.history[command.replace?'replaceState':'pushState']({},'',next.href);
        notifyIslandRoutes();
      }
      return;
    }
    var target=islandTarget(bridge,command.target);
    if(!target)throw new Error('island target is no longer mounted');
    switch(command.op){
      case 'set_text': setElementText(target,command.text); break;
      case 'set_hidden': target.hidden=command.hidden; break;
      case 'set_disabled':
        if(!('disabled' in target))throw new Error('target is not a disableable control');
        target.disabled=command.disabled;
        if(target.hasAttribute('aria-disabled'))target.setAttribute('aria-disabled',String(command.disabled));
        break;
      case 'set_value':
        if(!('value' in target)||target.type==='file')throw new Error('target is not a value control');
        if(target.value!==command.value)target.value=command.value;
        break;
      case 'set_checked':
        if(!('checked' in target))throw new Error('target is not a checkable control');
        target.checked=command.checked;
        break;
      case 'toggle_class': target.classList.toggle(command.class,command.enabled); break;
      case 'focus':
        if(target.tabIndex<0&&!target.hasAttribute('tabindex'))target.tabIndex=-1;
        target.focus({preventScroll:true});
        break;
      case 'reveal':
        target.scrollIntoView({block:command.nearest?'nearest':'start',inline:'nearest'});
        break;
      case 'show_modal':
        if(typeof target.showModal!=='function')throw new Error('target is not a native dialog');
        if(!target.open)target.showModal();
        break;
      case 'close_modal':
        if(typeof target.close!=='function')throw new Error('target is not a native dialog');
        if(target.open)target.close();
        break;
      case 'scroll_to_point':
        if(!Number.isFinite(command.x)||!Number.isFinite(command.y))throw new Error('invalid scroll point');
        target.scrollLeft=target.scrollWidth*Math.max(0,Math.min(1,command.x))-target.clientWidth/2;
        target.scrollTop=target.scrollHeight*Math.max(0,Math.min(1,command.y))-target.clientHeight/2;
        break;
      case 'notify_host':
        if(!isProviderHost(target,bridge)||!safeHostTopic(command.topic))throw new Error('invalid island provider message');
        target.dispatchEvent(new CustomEvent(command.topic,{bubbles:true,detail:command.detail}));
        break;
      default: throw new Error('unsupported island DOM command');
    }
  }

  function safeHostTopic(topic){
    return typeof topic==='string'&&/^[a-z][a-z0-9_-]{0,40}:[a-z][a-z0-9_-]{0,40}$/.test(topic)&&!topic.startsWith('fission:');
  }

  function captureIslandUi(root){
    var active=document.activeElement;
    return {
      focus:active&&root.contains(active)?active.getAttribute('data-fission-node'):null,
      dialogs:Array.from(root.querySelectorAll('dialog[open][data-fission-node]')).map(function(el){
        return el.getAttribute('data-fission-node');
      }),
      scroll:Array.from(root.querySelectorAll('[data-fission-node]')).filter(function(el){
        return el.scrollLeft||el.scrollTop;
      }).map(function(el){return [el.getAttribute('data-fission-node'),el.scrollLeft,el.scrollTop];})
    };
  }

  function restoreIslandUi(root,saved){
    function find(id){return root.querySelector('[data-fission-node="'+cssEscape(id)+'"]');}
    saved.dialogs.forEach(function(id){
      var dialog=find(id);
      if(dialog&&typeof dialog.showModal==='function'&&!dialog.open)dialog.showModal();
    });
    saved.scroll.forEach(function(position){
      var el=find(position[0]);
      if(el){el.scrollLeft=position[1];el.scrollTop=position[2];}
    });
    if(saved.focus){
      var el=find(saved.focus);
      if(el&&document.activeElement!==el)el.focus({preventScroll:true});
    }
  }

  function sendIslandEvent(bridge,event){
    try{
      dispatchBridgeEvent(bridge,{
        type:'browser_event',
        event:event,
        sequence:++bridge.sequence
      });
    }catch(error){
      setTextBySemantics(bridge.statusSemantics,'Island failed: '+error.message);
    }
  }

  function bindIslandEvents(bridge,bindings){
    bridge.islandBindings=bindings;
    if(bridge.islandEventsBound||!bridge.mount)return;
    bridge.islandEventsBound=true;
    var root=bridge.mount;
    var topics=new Set(bindings.filter(function(binding){
      return binding.event==='host_message'&&safeHostTopic(binding.topic);
    }).map(function(binding){return binding.topic;}));
    topics.forEach(function(topic){
      listenOn(bridge,root,topic,function(event){
        if(!(event instanceof CustomEvent))return;
        var binding=bridge.islandBindings.find(function(binding){
          return binding.event==='host_message'&&binding.topic===topic&&islandTarget(bridge,binding.target)===event.target;
        });
        if(binding)queueMicrotask(function(){
          sendIslandEvent(bridge,{event:'host_message',target:binding.target,topic:topic,detail:event.detail??null});
        });
      });
    });
    function matching(kind,event){
      return bridge.islandBindings.find(function(binding){
        if(binding.event!==kind)return false;
        var target=islandTarget(bridge,binding.target);
        return target&&target.contains(event.target);
      });
    }
    if(bridge.module&&bindings.some(function(b){return b.event==='files_dropped';})){
      var receiveFiles=function(event){
        if(event.defaultPrevented||!Array.from(event.dataTransfer?.types||[]).includes('Files'))return;
        var binding=matching('files_dropped',event);
        if(!binding)return;
        event.preventDefault();
        if(event.type==='dragover'){event.dataTransfer.dropEffect='copy';return;}
        var key=Symbol.for('fission.island.dropped-files');
        root[key]={files:event.dataTransfer.files,signal:bridge.listeners.signal};
        try{
          dispatchBridgeEvent(bridge,{type:'file_drop',target:binding.target,sequence:++bridge.sequence});
        }finally{
          delete root[key];
        }
      };
      listenOn(bridge,root,'dragover',receiveFiles);
      listenOn(bridge,root,'drop',receiveFiles);
    }
    listenOn(bridge,root,'keydown',function(event){
      if(event.defaultPrevented||event.isComposing||event.altKey||event.ctrlKey||event.metaKey||event.shiftKey)return;
      if(event.target.closest('input,textarea,select,[contenteditable=true]'))return;
      var binding=matching('key',event);
      if(!binding||!binding.keys.includes(event.key))return;
      event.preventDefault();
      sendIslandEvent(bridge,{event:'key',target:binding.target,key:event.key});
    });
    function closeDialog(event){
      var binding=matching('dialog_closed',event);
      if(!binding||islandTarget(bridge,binding.target)!==event.target)return;
      event.preventDefault();
      sendIslandEvent(bridge,{event:'dialog_closed',target:binding.target});
    }
    listenOn(bridge,root,'cancel',closeDialog,true);
    listenOn(bridge,root,'click',function(event){
      if(event.target.tagName==='DIALOG'){closeDialog(event);return;}
      if(event.defaultPrevented||event.button!==0||event.ctrlKey||event.metaKey||event.shiftKey||event.altKey)return;
      var binding=matching('point',event);
      if(!binding)return;
      var bounds=islandTarget(bridge,binding.target).getBoundingClientRect();
      if(!bounds.width||!bounds.height)return;
      sendIslandEvent(bridge,{
        event:'point',target:binding.target,
        x:(event.clientX-bounds.left)/bounds.width,y:(event.clientY-bounds.top)/bounds.height
      });
    });
    bindIslandGestures(root,bridge,matching);
  }

  function bindIslandGestures(root,bridge,matching){
    var swipe=null;
    var pinch=null;
    var pendingPinch=null;
    var pinchFrame=null;
    bridge.listeners?.signal.addEventListener('abort',function(){
      if(pinchFrame!==null)cancelAnimationFrame(pinchFrame);
    },{once:true});
    function flushPinch(){
      var event=pendingPinch;
      pendingPinch=null;
      pinchFrame=null;
      if(event)sendIslandEvent(bridge,event);
    }
    var distance=function(touches){
      return Math.hypot(touches[1].clientX-touches[0].clientX,touches[1].clientY-touches[0].clientY);
    };
    listenOn(bridge,root,'touchstart',function(event){
      var binding=matching('swipe',event);
      var point=event.touches[0];
      swipe=binding&&event.touches.length===1
        ?{target:binding.target,x:point.clientX,y:point.clientY}:null;
      binding=matching('pinch',event);
      if(!binding||event.touches.length!==2){pinch=null;return;}
      var pane=islandTarget(bridge,binding.target);
      var bounds=pane.getBoundingClientRect();
      if(!bounds.width||!bounds.height)return;
      pinch={
        target:binding.target,distance:distance(event.touches),
        x:((point.clientX+event.touches[1].clientX)/2-bounds.left+pane.scrollLeft)/Math.max(bounds.width,pane.scrollWidth),
        y:((point.clientY+event.touches[1].clientY)/2-bounds.top+pane.scrollTop)/Math.max(bounds.height,pane.scrollHeight)
      };
    },{passive:true});
    listenOn(bridge,root,'touchmove',function(event){
      if(!pinch||!pinch.distance||event.touches.length!==2)return;
      if(event.cancelable)event.preventDefault();
      var current=distance(event.touches);
      if(!current)return;
      var scale=current/pinch.distance;
      if(pendingPinch)pendingPinch.scale*=scale;
      else pendingPinch={event:'pinch',target:pinch.target,scale:scale,x:pinch.x,y:pinch.y};
      if(pinchFrame===null)pinchFrame=requestAnimationFrame(flushPinch);
      pinch.distance=current;
    },{passive:false});
    listenOn(bridge,root,'touchend',function(event){
      pinch=null;
      var start=swipe;
      swipe=null;
      if(!start||!event.changedTouches.length)return;
      var end=event.changedTouches[0];
      var dx=end.clientX-start.x,dy=end.clientY-start.y;
      if(Math.abs(dx)<40||Math.abs(dx)<1.5*Math.abs(dy))return;
      if(event.cancelable)event.preventDefault();
      sendIslandEvent(bridge,{event:'swipe',target:start.target,dx:dx,dy:dy});
    },{passive:false});
    listenOn(bridge,root,'touchcancel',function(){
      if(pinchFrame!==null)cancelAnimationFrame(pinchFrame);
      pendingPinch=null;pinchFrame=null;swipe=null;pinch=null;
    });
  }

  // Defer genuine replacements until a native drag or an edit without
  // selection APIs (notably type=number) has been committed.
  function flushDeferredDomReplacements(bridge){
    if(!bridge||bridge.activeRangeNode||bridge.activeNonSelectableTextNode)return;
    var deferred=bridge.deferredDomReplacements;
    bridge.deferredDomReplacements=null;
    if(!deferred)return;
    Object.keys(deferred).forEach(function(key){
      var op=deferred[key];
      var el=targetForOp(op,bridge);
      if(el){
        replaceChildrenHtml(bridge,el,op.html);
        op.text?.forEach(function(patch){patchIslandText(bridge,el,patch);});
      }
    });
  }

  function finishControlInteraction(bridge,kind,node){
    if(kind==='range'&&bridge.activeRangeNode===node)bridge.activeRangeNode=null;
    if(kind==='text'&&bridge.activeNonSelectableTextNode===node)bridge.activeNonSelectableTextNode=null;
    if(bridge.deferredDomFlushScheduled)return;
    bridge.deferredDomFlushScheduled=true;
    bridge.flushTimer=setTimeout(function(){
      bridge.deferredDomFlushScheduled=false;
      if(bridge.disposed)return;
      flushDeferredDomReplacements(bridge);
    },0);
  }

  function setStylesheet(bridge,id,css){
    if(typeof id!=='string'||!/^[A-Za-z0-9_\-:.]+$/.test(id)||typeof css!=='string')return;
    var style=document.getElementById(id);
    if(!style){
      style=document.createElement('style');
      style.id=id;
      document.head.appendChild(style);
      if(bridge.kind==='island')(bridge.styles??=new Set()).add(style);
    }
    if(style.tagName==='STYLE'&&style.textContent!==css)style.textContent=css;
  }

  function bindEvent(bridge,binding){
    if(!binding||!safeSemantics(binding.semantics))return;
    var event=String(binding.event||'');
    if(['click','input','change','submit'].indexOf(event)===-1)return;
    var el=bySemantics(binding.semantics);
    if(!el)return;
    var key=binding.semantics+'\u0000'+event+'\u0000'+JSON.stringify(binding.message||{});
    if(!firstBinding(bridge,el,key))return;
    var handler=function(domEvent){
      if(event==='submit')domEvent.preventDefault();
      var payload={
        type:'event',
        artifact:{kind:bridge.kind,id:bridge.id},
        binding:{semantics:binding.semantics,event:event,message:binding.message||{}},
        value:domEvent&&domEvent.target&&'value'in domEvent.target?String(domEvent.target.value):null,
        checked:domEvent&&domEvent.target&&'checked'in domEvent.target?!!domEvent.target.checked:null,
        sequence:++bridge.sequence
      };
      try{dispatchBridgeEvent(bridge,payload);}catch(error){setTextBySemantics(bridge.statusSemantics,bridge.kind+' failed: '+error.message);}
    };
    listenOn(bridge,el,event,handler);
    if(event==='click'){
      listenOn(bridge,el,'keydown',function(domEvent){
        if(domEvent.key==='Enter'||domEvent.key===' '){
          domEvent.preventDefault();
          handler(domEvent);
        }
      });
    }
  }

  function browserActionRoot(bridge){
    if(bridge?.mount)return bridge.mount;
    if(bridge&&bridge.kind==='island'&&bridge.config&&bridge.config.mount_id){
      return document.getElementById(bridge.config.mount_id)||bySemantics(bridge.config.mount_id);
    }
    return document;
  }

  function captureFocusedTextControl(root){
    var active=document.activeElement;
    if(!active||!root.contains(active)||!active.matches('input[data-fission-node],textarea[data-fission-node]'))return null;
    return{
      node:active.getAttribute('data-fission-node'),
      start:typeof active.selectionStart==='number'?active.selectionStart:null,
      end:typeof active.selectionEnd==='number'?active.selectionEnd:null,
      direction:active.selectionDirection||'none'
    };
  }

  function textControlByNode(root,node){
    var controls=root.querySelectorAll('input[data-fission-node],textarea[data-fission-node]');
    for(var index=0;index<controls.length;index++){
      if(controls[index].getAttribute('data-fission-node')===node)return controls[index];
    }
    return null;
  }

  function restoreFocusedTextControl(root,focused){
    if(!focused||!focused.node)return;
    var control=textControlByNode(root,focused.node);
    if(!control)return;
    control.focus({preventScroll:true});
    if(focused.start!==null&&focused.end!==null&&typeof control.setSelectionRange==='function'){
      try{control.setSelectionRange(focused.start,focused.end,focused.direction);}catch(_error){}
    }
  }

  function controlledMenu(root,controls){
    if(!controls)return null;
    var menu=document.getElementById(controls);
    return menu&&root.contains(menu)&&menu.getAttribute('role')==='menu'?menu:null;
  }

  function menuController(root,controls){
    var candidates=root.querySelectorAll('[aria-haspopup="menu"][aria-controls]');
    for(var index=0;index<candidates.length;index++){
      if(candidates[index].getAttribute('aria-controls')===controls)return candidates[index];
    }
    return null;
  }

  function enabledMenuItems(menu){
    return Array.prototype.filter.call(menu.querySelectorAll('[role="menuitem"]'),function(item){
      return item.getAttribute('aria-disabled')!=='true'&&!item.disabled;
    });
  }

  function captureMenuFocus(root){
    var active=document.activeElement;
    if(!active||!root.contains(active))return null;
    if(active.matches('[aria-haspopup="menu"][aria-controls]')){
      return{controls:active.getAttribute('aria-controls'),edge:'first',returnToTrigger:false};
    }
    var menu=active.closest('[role="menu"]');
    if(menu&&menu.id)return{controls:menu.id,edge:'first',returnToTrigger:true};
    return null;
  }

  function restoreMenuFocus(bridge,root,captured){
    var state=bridge.pendingMenuFocus||captured;
    bridge.pendingMenuFocus=null;
    if(!state||!state.controls)return;
    var trigger=menuController(root,state.controls);
    var menu=controlledMenu(root,state.controls);
    if(menu&&trigger&&trigger.getAttribute('aria-expanded')==='true'&&!state.returnToTrigger){
      var items=enabledMenuItems(menu);
      var item=state.edge==='last'?items[items.length-1]:items[0];
      if(item)item.focus({preventScroll:true});
    }else if(trigger&&state.returnToTrigger){
      trigger.focus({preventScroll:true});
    }
  }

  function bindMenuKeyboard(bridge,root){
    root.querySelectorAll('[aria-haspopup="menu"][aria-controls]').forEach(function(trigger){
      if(!firstBinding(bridge,trigger,'fissionMenuTriggerBound'))return;
      listenOn(bridge,trigger,'keydown',function(event){
        if(event.key!=='ArrowDown'&&event.key!=='ArrowUp')return;
        event.preventDefault();
        var controls=trigger.getAttribute('aria-controls');
        var edge=event.key==='ArrowUp'?'last':'first';
        var menu=controlledMenu(root,controls);
        if(menu&&trigger.getAttribute('aria-expanded')==='true'){
          var items=enabledMenuItems(menu);
          var item=edge==='last'?items[items.length-1]:items[0];
          if(item)item.focus();
          return;
        }
        bridge.pendingMenuFocus={controls:controls,edge:edge,returnToTrigger:false};
        trigger.click();
      });
    });
    root.querySelectorAll('[role="menu"]').forEach(function(menu){
      if(!firstBinding(bridge,menu,'fissionMenuKeyboardBound'))return;
      listenOn(bridge,menu,'keydown',function(event){
        var items=enabledMenuItems(menu);
        if(!items.length)return;
        var index=items.indexOf(document.activeElement);
        var next=null;
        if(event.key==='ArrowDown')next=items[(index+1+items.length)%items.length];
        else if(event.key==='ArrowUp')next=items[(index-1+items.length)%items.length];
        else if(event.key==='Home')next=items[0];
        else if(event.key==='End')next=items[items.length-1];
        else if(event.key==='Escape'){
          event.preventDefault();
          var trigger=menuController(root,menu.id);
          if(trigger){
            bridge.pendingMenuFocus={controls:menu.id,edge:'first',returnToTrigger:true};
            trigger.click();
          }
          return;
        }
        if(next){event.preventDefault();next.focus();}
      });
    });
  }

  function utf8Offset(value,utf16Offset){
    var bounded=Math.max(0,Math.min(value.length,typeof utf16Offset==='number'?utf16Offset:value.length));
    if(bounded>0&&bounded<value.length){
      var previous=value.charCodeAt(bounded-1);
      var next=value.charCodeAt(bounded);
      if(previous>=0xD800&&previous<=0xDBFF&&next>=0xDC00&&next<=0xDFFF)bounded-=1;
    }
    return textEncoder.encode(value.slice(0,bounded)).length;
  }

  function textControlSelection(el,value){
    var start=typeof el.selectionStart==='number'?el.selectionStart:value.length;
    var end=typeof el.selectionEnd==='number'?el.selectionEnd:start;
    var backward=el.selectionDirection==='backward';
    return{
      caret:utf8Offset(value,backward?start:end),
      anchor:utf8Offset(value,backward?end:start)
    };
  }

  function bindFissionBrowserActions(bridge){
    var root=browserActionRoot(bridge);
    if(!root)return;
    root.querySelectorAll('[data-fission-browser-range-action="true"]').forEach(function(el){
      if(!firstBinding(bridge,el,'fissionBrowserRangeActionBound'))return;
      listenOn(bridge,el,'input',function(){
        var node=el.getAttribute('data-fission-node')||'';
        bridge.activeRangeNode=node;
        var payload={
          type:'event',
          artifact:{kind:bridge.kind,id:bridge.id},
          binding:{
            semantics:el.getAttribute('data-fission-semantics')||null,
            event:'input',
            message:{
              fission_browser_range_action:true,
              target_node:el.getAttribute('data-fission-action-target')||''
            }
          },
          value:String(el.value==null?'':el.value),
          checked:null,
          sequence:++bridge.sequence
        };
        try{dispatchBridgeEvent(bridge,payload);}catch(error){setTextBySemantics(bridge.statusSemantics,bridge.kind+' failed: '+error.message);}
      });
      listenOn(bridge,el,'change',function(){finishControlInteraction(bridge,'range',el.getAttribute('data-fission-node')||'');});
      listenOn(bridge,el,'blur',function(){finishControlInteraction(bridge,'range',el.getAttribute('data-fission-node')||'');});
      listenOn(bridge,el,'pointercancel',function(){finishControlInteraction(bridge,'range',el.getAttribute('data-fission-node')||'');});
    });
    root.querySelectorAll('[data-fission-browser-action="true"]').forEach(function(el){
      if(!firstBinding(bridge,el,'fissionBrowserActionBound'))return;
      var nativeCheckable=el.matches('input[type="checkbox"],input[type="radio"]');
      var handler=function(domEvent){
        if(!nativeCheckable)domEvent.preventDefault();
        var payload={
          type:'event',
          artifact:{kind:bridge.kind,id:bridge.id},
          binding:{
            semantics:el.getAttribute('data-fission-semantics')||null,
            event:nativeCheckable?'change':'click',
            message:{
              fission_browser_action:true,
              action_id:el.getAttribute('data-fission-action-id')||'',
              target_node:el.getAttribute('data-fission-action-target')||'',
              payload_hex:el.getAttribute('data-fission-action-payload')||''
            }
          },
          value:null,
          checked:nativeCheckable?!!el.checked:null,
          sequence:++bridge.sequence
        };
        try{dispatchBridgeEvent(bridge,payload);}catch(error){setTextBySemantics(bridge.statusSemantics,bridge.kind+' failed: '+error.message);}
      };
      listenOn(bridge,el,nativeCheckable?'change':'click',handler);
    });
    root.querySelectorAll('[data-fission-browser-text-action="true"]').forEach(function(el){
      if(!firstBinding(bridge,el,'fissionBrowserTextActionBound'))return;
      var composing=false;
      el.__fissionBrowserComposing=false;
      var compositionCommitValue=null;
      var pendingBeforeInput=null;
      listenOn(bridge,el,'compositionstart',function(){
        composing=true;
        el.__fissionBrowserComposing=true;
        compositionCommitValue=null;
      });
      listenOn(bridge,el,'beforeinput',function(domEvent){
        pendingBeforeInput={
          inputType:String(domEvent.inputType||''),
          data:domEvent.data==null?null:String(domEvent.data),
          cancelable:Boolean(domEvent.cancelable)
        };
      });
      var dispatchTextInput=function(domEvent){
        if(composing||domEvent.isComposing)return;
        var value=String(el.value==null?'':el.value);
        if(typeof el.selectionStart!=='number'){
          bridge.activeNonSelectableTextNode=el.getAttribute('data-fission-node')||'';
        }
        if(domEvent.type==='input'&&compositionCommitValue!==null){
          var duplicateCompositionInput=value===compositionCommitValue;
          compositionCommitValue=null;
          if(duplicateCompositionInput)return;
        }
        var selection=textControlSelection(el,value);
        var payload={
          type:'event',
          artifact:{kind:bridge.kind,id:bridge.id},
          binding:{
            semantics:el.getAttribute('data-fission-semantics')||null,
            event:'input',
            message:{
              fission_browser_text_action:true,
              target_node:el.getAttribute('data-fission-action-target')||''
            }
          },
          value:value,
          caret:selection.caret,
          anchor:selection.anchor,
          input_type:String(domEvent.inputType||(pendingBeforeInput&&pendingBeforeInput.inputType)||''),
          input_data:domEvent.data==null?(pendingBeforeInput&&pendingBeforeInput.data):String(domEvent.data),
          input_cancelable:pendingBeforeInput&&pendingBeforeInput.cancelable===true,
          sequence:++bridge.sequence
        };
        pendingBeforeInput=null;
        try{dispatchBridgeEvent(bridge,payload);}catch(error){setTextBySemantics(bridge.statusSemantics,bridge.kind+' failed: '+error.message);}
      };
      listenOn(bridge,el,'compositionend',function(domEvent){
        composing=false;
        el.__fissionBrowserComposing=false;
        compositionCommitValue=String(el.value==null?'':el.value);
        dispatchTextInput(domEvent);
      });
      listenOn(bridge,el,'input',dispatchTextInput);
      listenOn(bridge,el,'change',function(){finishControlInteraction(bridge,'text',el.getAttribute('data-fission-node')||'');});
      listenOn(bridge,el,'blur',function(){finishControlInteraction(bridge,'text',el.getAttribute('data-fission-node')||'');});
    });
    bindMenuKeyboard(bridge,root);
  }

  if(globalThis.__FISSION_SERVER_RUNTIME_TEST_HOOK__){
    globalThis.__FISSION_SERVER_RUNTIME_TEST_HOOK__={
      bindFissionBrowserActions:bindFissionBrowserActions,
      captureFocusedTextControl:captureFocusedTextControl,
      restoreFocusedTextControl:restoreFocusedTextControl,
      captureMenuFocus:captureMenuFocus,
      restoreMenuFocus:restoreMenuFocus,
      bindMenuKeyboard:bindMenuKeyboard,
      positionFlyout:positionFlyout,
      positionFissionFlyouts:positionFissionFlyouts,
      handleBridgeRequest:handleBridgeRequest,
      textControlSelection:textControlSelection,
      utf8Offset:utf8Offset,
      applyDomOp:applyDomOp,
      flushDeferredDomReplacements:flushDeferredDomReplacements,
      navigateInScope:navigateInScope,bindIslandRoute:bindIslandRoute,bridgeInstances:bridgeInstances,
      notifyIslandRoutes:notifyIslandRoutes,subscribeState:subscribeState,applyIslandDomCommand:applyIslandDomCommand,
      scheduleHydration:scheduleHydration,refreshIslandObservers:refreshIslandObservers,
      islandModuleLoader:islandModuleLoader,
      disposeIslandObservers:disposeIslandObservers,bindControllerControls:bindControllerControls,
      updateIslandVideo,refreshIslandVideos,disposeIslandVideos,disposeIsland
    };
  }

  function announce(text,politeness){
    var region=document.getElementById('fission-live-region');
    if(!region){
      region=document.createElement('div');
      region.id='fission-live-region';
      region.style.position='absolute';
      region.style.width='1px';
      region.style.height='1px';
      region.style.overflow='hidden';
      region.style.clip='rect(0 0 0 0)';
      document.body.appendChild(region);
    }
    region.setAttribute('aria-live',politeness==='assertive'?'assertive':'polite');
    region.textContent=String(text||'');
  }

  function bridgeBootPayload(config,kind){
    return {
      type:'boot',
      protocol_version:1,
      artifact:{kind:kind,id:config.id},
      route:currentManifest.route||window.location.pathname,
      location:browserLocation(),
      mount_id:config.mount_id||null,
      root_node_id:config.root_node_id||config.mount_id||null,
      theme_id:document.documentElement.getAttribute('data-theme')||'default',
      locale:document.documentElement.lang||'en',
      props:config.props||{}
    };
  }

  function sendIslandLifecycle(bridge,type){
    try{
      dispatchBridgeEvent(bridge,{
        type:type,
        now_ms:Math.floor(performance.now()),
        sequence:++bridge.sequence
      });
    }catch(error){
      setTextBySemantics(bridge.statusSemantics,'Island failed: '+error.message);
    }
  }

  function disposeIsland(bridge){
    if(bridge.disposed)return;
    bridge.disposed=true;
    bridge.listeners?.abort();
    disposeIslandObservers(bridge);
    disposeIslandVideos(bridge);
    clearTimeout(bridge.timer);
    clearTimeout(bridge.flushTimer);
    bridge.deferredDomReplacements=null;
    bridge.styles?.forEach(function(style){style.remove();});
    bridge.mount?.removeAttribute('data-fission-island-loaded');
    if(bridge.mount)disposeProviderHosts(bridge.mount,bridge);
    sendIslandLifecycle(bridge,'dispose');
    var index=bridgeInstances.indexOf(bridge);
    if(index>=0)bridgeInstances.splice(index,1);
  }

  var islandSlots=new Map();
  var islandObserver;

  function scheduleHydration(mount,margin,load){
    var started=false;
    var observer;
    var controller=new AbortController();
    function start(){
      if(started||controller.signal.aborted||!mount.isConnected)return;
      started=true;
      if(observer)observer.disconnect();
      load(mount,controller.signal);
    }
    if(Number.isInteger(margin)&&margin>=0&&typeof IntersectionObserver==='function'){
      observer=new IntersectionObserver(function(entries){
        if(entries.some(function(entry){return entry.isIntersecting;}))start();
      },{rootMargin:margin+'px'});
      observer.observe(mount);
    }else start();
    return function(){
      controller.abort();
      if(observer)observer.disconnect();
    };
  }

  function reconcileIslandMounts(changes){
    bridgeInstances.slice().forEach(function(bridge){
      if(bridge.kind==='island'&&bridge.mount&&!bridge.mount.isConnected)disposeIsland(bridge);
      else if(bridge.controller&&bridge.observedTargets&&changes?.some(function(change){
        return bridge.mount.contains(change.target);
      }))refreshIslandObservers(bridge);
    });
    (currentManifest.islands||[]).forEach(function(config){
      var slot=islandSlots.get(config);
      if(slot&&slot.mount.isConnected)return;
      if(slot){slot.cancel();islandSlots.delete(config);}
      var mount=document.getElementById(config.mount_id)||bySemantics(config.mount_id);
      if(!mount)return;
      var cancel=scheduleHydration(mount,config.visibility_margin_px,function(root,signal){
        instantiateArtifact(config,'island',root,signal).catch(function(error){
          if(!signal.aborted)setTextBySemantics('island-status:'+config.id,'Island failed: '+error.message);
        });
      });
      islandSlots.set(config,{mount:mount,cancel:cancel});
    });
  }

  function observeIslandLifecycle(){
    if(typeof MutationObserver==='function'){
      islandObserver=new MutationObserver(reconcileIslandMounts);
      islandObserver.observe(document.documentElement,{childList:true,subtree:true});
    }
    reconcileIslandMounts();
  }

  function workerRuntimeSource(){
    return `
var textEncoder=new TextEncoder();
var textDecoder=new TextDecoder();
var bridge=null;
function getMemory(exports){
  if(exports&&exports.memory instanceof WebAssembly.Memory)return exports.memory;
  return null;
}
function readOutput(exports){
  var ptrFn=exports.fission_bridge_output_ptr;
  var lenFn=exports.fission_bridge_output_len;
  var memory=getMemory(exports);
  if(typeof ptrFn!=='function'||typeof lenFn!=='function'||!memory)return null;
  var ptr=ptrFn();
  var len=lenFn();
  if(!len)return null;
  return JSON.parse(textDecoder.decode(new Uint8Array(memory.buffer,ptr,len)));
}
function callBridge(exportName,payload){
  var exports=bridge.exports;
  var fn=exports[exportName];
  var alloc=exports.fission_bridge_alloc;
  var dealloc=exports.fission_bridge_dealloc;
  var memory=getMemory(exports);
  if(typeof fn!=='function'||typeof alloc!=='function'||typeof dealloc!=='function'||!memory)throw new Error('artifact does not export the Fission browser bridge ABI');
  var data=textEncoder.encode(JSON.stringify(payload||{}));
  var ptr=alloc(data.length);
  new Uint8Array(memory.buffer,ptr,data.length).set(data);
  try{
    var code=fn(ptr,data.length);
    var output=readOutput(exports);
    if(output)self.postMessage({kind:'output',output:output});
    if(code!==0)throw new Error('artifact returned bridge error '+code);
  }finally{
    dealloc(ptr,data.length);
  }
}
self.onmessage=function(event){
  var message=event.data||{};
  if(message.kind==='boot'){
    fetch(message.artifact).then(function(response){
      if(!response.ok)throw new Error(message.artifact+' returned '+response.status);
      return response.arrayBuffer();
    }).then(function(bytes){
      return WebAssembly.instantiate(bytes,{});
    }).then(function(result){
      bridge={exports:result.instance.exports,entryExport:message.entryExport,eventExport:message.eventExport};
      callBridge(bridge.entryExport,message.payload);
      self.postMessage({kind:'ready'});
    }).catch(function(error){
      self.postMessage({kind:'error',message:error.message});
    });
  }else if(message.kind==='event'&&bridge){
    try{callBridge(bridge.eventExport,message.payload);}catch(error){self.postMessage({kind:'error',message:error.message});}
  }
};`;
  }

  function instantiateWorkerArtifact(config,statusSemantics){
    var bridge={
      id:config.id,
      kind:'worker',
      config:config,
      worker:null,
      eventExport:'fission_worker_event',
      statusSemantics:statusSemantics,
      sequence:0
    };
    bridgeInstances.push(bridge);
    var scriptUrl=URL.createObjectURL(new Blob([workerRuntimeSource()],{type:'application/javascript'}));
    var worker=new Worker(scriptUrl);
    bridge.worker=worker;
    worker.onmessage=function(event){
      var message=event.data||{};
      if(message.kind==='output')applyBridgeOutput(bridge,message.output);
      else if(message.kind==='error')setTextBySemantics(statusSemantics,'Worker failed: '+message.message);
      else if(message.kind==='ready')URL.revokeObjectURL(scriptUrl);
    };
    worker.onerror=function(error){
      setTextBySemantics(statusSemantics,'Worker failed: '+(error.message||'browser worker error'));
      URL.revokeObjectURL(scriptUrl);
    };
    worker.postMessage({
      kind:'boot',
      artifact:new URL(config.artifact,window.location.href).href,
      entryExport:'fission_worker_entry',
      eventExport:'fission_worker_event',
      payload:bridgeBootPayload(config,'worker')
    });
    return Promise.resolve(bridge);
  }

  var sqliteReady;
  function prepareBrowserSqlite(){
    if(!currentManifest.browser_sqlite_app_id)return Promise.resolve();
    if(!sqliteReady){
      sqliteReady=import('/__fission/sqlite/fission-sqlite.mjs').then(function(module){
        module.installFissionSqlite({appId:currentManifest.browser_sqlite_app_id});
      });
    }
    return sqliteReady;
  }

  var loadIslandModule=islandModuleLoader(function(url){
    return prepareBrowserSqlite().then(function(){return import(url);});
  });

  function instantiateArtifact(config,kind,mount,signal){
    if(!config||!config.artifact)return Promise.resolve(null);
    var statusSemantics=(kind==='worker'?'worker-status:':'island-status:')+config.id;
    if(kind==='worker'&&typeof Worker==='function'){
      return instantiateWorkerArtifact(config,statusSemantics);
    }
    var artifact=new URL(config.artifact,window.location.href);
    var moduleArtifact=kind==='island'&&artifact.pathname.endsWith('.mjs');
    var load=moduleArtifact
      ? loadIslandModule(artifact.href,signal)
      : fetch(artifact.href,{signal:signal}).then(function(response){
          if(!response.ok)throw new Error(config.artifact+' returned '+response.status);
          return response.arrayBuffer();
        }).then(function(bytes){
          return WebAssembly.instantiate(bytes,{});
        }).then(function(result){return result.instance.exports;});
    return load.then(function(exports){
      if(kind==='island'&&(signal.aborted||!mount.isConnected))return null;
      var bridge={
        id:config.id,
        kind:kind,
        config:config,
        exports:exports,
        module:moduleArtifact,
        listeners:new AbortController(),
        mount:mount,
        entryExport:kind==='worker'?'fission_worker_entry':'fission_island_entry',
        eventExport:kind==='worker'?'fission_worker_event':'fission_island_event',
        statusSemantics:statusSemantics,
        sequence:0
      };
      var controller='fission_island_controller_'+config.id;
      if(kind==='island'&&typeof exports[controller]==='function'){
        bridge.entryExport=bridge.eventExport=controller;
      }
      bridgeInstances.push(bridge);
      try{
        var boot=bridgeBootPayload(config,kind);
        boot.now_ms=Math.floor(performance.now());
        var output=callBridge(bridge,bridge.entryExport,boot);
        var failure=normalizeMessages(output).find(function(message){return message.type==='error';});
        if(failure)throw new Error(failure.message||'browser artifact boot failed');
      }catch(error){
        if(kind==='island')disposeIsland(bridge);
        throw error;
      }
      if(kind==='island'){
        setTextBySemantics(statusSemantics,'Island bridge ready');
        if(mount)mount.setAttribute('data-fission-island-loaded','true');
      }
      return bridge;
    });
  }

  var currentManifest={};
  document.addEventListener('DOMContentLoaded',function(){
    positionFissionFlyouts(document);
    var manifestEl=document.getElementById('fission-route-manifest');
    if(!manifestEl)return;
    try{currentManifest=JSON.parse(manifestEl.textContent||'{}');}catch(error){return;}
    if((currentManifest.islands||[]).length)observeIslandLifecycle();
    (currentManifest.workers||[]).forEach(function(worker){
      instantiateArtifact(worker,'worker').catch(function(error){setTextBySemantics('worker-status:'+worker.id,'Worker failed: '+error.message);});
    });
  });
  window.addEventListener('fission:island-wake',function(event){
    bridgeInstances.forEach(function(bridge){
      if(bridge.kind!=='island'||bridge.id!==event.detail||bridge.wakeScheduled)return;
      bridge.wakeScheduled=true;
      queueMicrotask(function(){
        bridge.wakeScheduled=false;
        if(bridge.mount&&!bridge.mount.isConnected)disposeIsland(bridge);
        if(!bridge.disposed)sendIslandLifecycle(bridge,'wake');
      });
    });
  });
  window.addEventListener('pagehide',function(event){
    if(event.persisted)return;
    if(islandObserver)islandObserver.disconnect();
    islandSlots.forEach(function(slot){slot.cancel();});
    islandSlots.clear();
    bridgeInstances.slice().forEach(function(bridge){
      if(bridge.kind==='island')disposeIsland(bridge);
    });
  });
  window.addEventListener('hashchange',notifyIslandRoutes);
  window.addEventListener('popstate',function(){
    notifyIslandRoutes();
    bridgeInstances.forEach(function(bridge){
      if(bridge.kind==='island'&&(bridge.islandBindings||[]).some(function(binding){return binding.event==='history';})){
        sendIslandEvent(bridge,{
          event:'history',path:window.location.pathname,
          query:window.location.search,fragment:window.location.hash
        });
      }
    });
  });
  document.addEventListener('visibilitychange',function(){
    bridgeInstances.forEach(function(bridge){
      if(bridge.kind==='island'&&(bridge.islandBindings||[]).some(function(binding){return binding.event==='visibility';})){
        sendIslandEvent(bridge,{event:'visibility',hidden:document.hidden});
      }
    });
  });
  window.addEventListener('resize',function(){positionFissionFlyouts(document);});
  window.addEventListener('scroll',function(){positionFissionFlyouts(document);},true);
