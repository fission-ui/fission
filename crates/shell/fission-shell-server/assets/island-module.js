  // A page may mount several independent controllers from the same module.
  // Keep the initialized exports, but cancel the download if all mounts go away.
  function islandModuleLoader(importModule){
    var modules=new Map();

    function load(url,signal){
      if(signal.aborted)return Promise.resolve(null);
      var entry=modules.get(url);
      if(entry?.ready)return entry.result;
      if(entry?.controller.signal.aborted){
        // wasm-bindgen memoizes initialization. Let its rejected promise
        // settle before a replacement mount tries to initialize it again.
        return entry.result.then(retry,retry);
      }
      function retry(){return load(url,signal);}
      if(!entry){
        var controller=new AbortController();
        entry={controller:controller,waiting:0,ready:false};
        modules.set(url,entry);
        entry.result=Promise.resolve().then(function(){
          if(!controller.signal.aborted)return importModule(url);
        }).then(function(module){
          if(controller.signal.aborted)return null;
          // Only generated modules opt into the adjacent Wasm request.
          // Custom and previously built modules own their default loader.
          if(!module.fissionIslandWasmUrl)return module.default();
          var request=new Request(module.fissionIslandWasmUrl,{signal:controller.signal});
          return module.default({module_or_path:request});
        });
        entry.result.then(function(){
          if(controller.signal.aborted)modules.delete(url);
          else entry.ready=true;
        },function(){modules.delete(url);});
      }

      ++entry.waiting;
      function release(){
        if(--entry.waiting===0)entry.controller.abort();
      }
      function detach(){signal.removeEventListener('abort',release);}
      signal.addEventListener('abort',release,{once:true});
      entry.result.then(detach,detach);
      return entry.result;
    }
    return load;
  }
