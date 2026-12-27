  // A native player belongs to its island. Neither the element nor a late
  // play() promise can address another player with the same id after remount.
  function detachIslandVideo(player){
    player.listeners?.abort();
    if(player.element)player.element.pause();
    player.element=null;
  }

  function disposeIslandVideos(bridge){
    bridge.videos?.forEach(detachIslandVideo);
    bridge.videos?.clear();
  }

  function refreshIslandVideos(bridge){
    bridge.videos.forEach(function(player,target){
      var el=bridge.mount.querySelector('video[data-fission-video="'+cssEscape(target)+'"]');
      if(el===player.element&&el?.getAttribute('src')===player.source)return;
      detachIslandVideo(player);
      if(el&&(!player.source||player.source===el.getAttribute('src')))attachIslandVideo(bridge,player,el);
    });
  }

  function updateIslandVideo(bridge,command){
    if(!bridge.mount||!/^[a-f0-9]{32}$/.test(command.target))return;
    if(!bridge.videos)bridge.videos=new Map();
    var player=bridge.videos.get(command.target);
    if(player&&(command.remove||command.reset)){
      detachIslandVideo(player);
      bridge.videos.delete(command.target);
      player=null;
    }
    if(command.remove)return;
    if(!player){
      player={element:null};
      bridge.videos.set(command.target,player);
    }
    player.command=Object.assign({},command);
    // A native range drag may defer the HTML containing the new player.
    if(bridge.deferredDomReplacements&&command.reset)return;
    if(!player.element)refreshIslandVideos(bridge);
    else applyVideoControls(player,false);
  }

  function attachIslandVideo(bridge,player,el){
    var listeners=new AbortController();
    player.element=el;
    player.source=el.getAttribute('src');
    player.listeners=listeners;
    player.report=function(event,error){
      if(listeners.signal.aborted||bridge.disposed||player.element!==el)return;
      var cmd=player.command;
      var position=Number.isFinite(el.currentTime)?Math.round(el.currentTime*1000):0;
      var status;
      if(el.error||error){
        status='Error';
        error=error||el.error.message||'Media error '+el.error.code;
      }else if(el.ended)status='Ended';
      else if(el.paused)status=cmd.status==='Stopped'&&position===0?'Stopped':'Paused';
      else status=event==='waiting'||el.seeking||el.readyState<3?'Buffering':'Playing';
      var update={
        type:'video_state',target:cmd.target,revision:cmd.revision,
        status:status,position_ms:Math.max(0,position),
        duration_ms:Number.isFinite(el.duration)?Math.max(0,Math.round(el.duration*1000)):null,
        muted:el.muted,volume:el.volume,rate:el.playbackRate,error:error||null
      };
      // Keep restoration data current if a layout change moves the player.
      Object.assign(cmd,update,{type:'island_video',seek_ms:null});
      dispatchBridgeEvent(bridge,Object.assign(update,{sequence:++bridge.sequence}));
    };
    var events=['loadedmetadata','durationchange','play','playing','pause','waiting','seeking',
      'seeked','timeupdate','volumechange','ratechange','ended','error'];
    function report(event){player.report(event.type);}
    events.forEach(function(type){el.addEventListener(type,report);});
    listeners.signal.addEventListener('abort',function(){
      events.forEach(function(type){el.removeEventListener(type,report);});
    },{once:true});
    applyVideoControls(player,true);
  }

  function applyVideoControls(player,attached){
    var el=player.element,cmd=player.command;
    var reject=function(error){
      if(player.element===el&&player.command===cmd){
        player.report('error',String(error.message||error));
      }
    };
    try{
      if(el.muted!==cmd.muted)el.muted=cmd.muted;
      if(el.volume!==cmd.volume)el.volume=cmd.volume;
      if(el.playbackRate!==cmd.rate)el.playbackRate=cmd.rate;
      var seek=cmd.seek_ms??(attached&&cmd.position_ms>0?cmd.position_ms:null);
      if(seek!==null)el.currentTime=seek/1000;
      if(!attached&&!cmd.playback_changed)return;
      if(cmd.status==='Playing'||cmd.status==='Buffering'){
        // Keep the call on the user activation stack.
        if(el.paused)el.play()?.catch(reject);
      }else if(!el.paused)el.pause();
    }catch(error){
      queueMicrotask(function(){reject(error);});
    }
  }
