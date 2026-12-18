<script lang="ts">
 import {onMount} from "svelte";
 import WidgetLayout from "/src/components/widgets/WidgetLayout.svelte";
 import {inspectorLayout} from "/src/stores/portfolio";
 import type {Layout} from "/wrapper/pkg/graphite_wasm_wrapper";

 let {floating=false}: {floating?:boolean}=$props();
 let open=$state(false);
 let x=$state(0), y=$state(0);
 // Reuse the backend's widget IDs so both views edit the same property.
 function compact(layout:Layout):Layout {
  const result:Layout=[];
  for(const group of layout){
   if(!("NodeSection" in group)){result.push(group);continue;}
   const section=group.NodeSection;
   const rows=section.layout.filter(row=>!("NodeSection" in row));
   if(rows.length)result.push({...group,NodeSection:{...section,draggable:false,layout:rows}});
   for(const child of section.layout){
    if("NodeSection" in child && /^(Road|Fill|Stroke|Opacity|Blend|Boolean Operation|Combine Paths|Text|Transform)$/i.test(child.NodeSection.name)){
     result.push(...compact([child]));
    }
   }
  }
  return result;
 }
 const layout=$derived.by(()=>compact(inspectorLayout));
 onMount(()=>{
  if(!floating)return;
  let pointerX=0,pointerY=0;
  function move(event:PointerEvent){pointerX=event.clientX;pointerY=event.clientY;}
  function key(event:KeyboardEvent){
   if(event.key==="Escape"&&open){open=false;event.stopImmediatePropagation();return;}
   if(event.key!=="F4"||event.altKey||event.ctrlKey||event.metaKey||event.repeat)return;
   event.preventDefault();event.stopImmediatePropagation();
   x=Math.max(0,Math.min(innerWidth-324,pointerX+12));
   y=Math.max(0,Math.min(innerHeight*.35,pointerY+12));
   open=!open;
  }
  window.addEventListener("pointermove",move);
  window.addEventListener("keydown",key,true);
  return ()=>{window.removeEventListener("pointermove",move);window.removeEventListener("keydown",key,true);};
 });
</script>
{#if !floating || open}
 <div class:quick-float={floating} style:left={x+"px"} style:top={y+"px"}>
  {#if floating}<button class="dismiss" onclick={()=>open=false}>Properties · F4 to close ×</button>{/if}
  <WidgetLayout layout={layout.length?layout:inspectorLayout} layoutTarget="Inspector" />
 </div>
{/if}
<style lang="scss">
 .quick-float {position:fixed;z-index:90;background:var(--color-3-darkgray);width:min(312px,98vw);max-height:62vh;overflow:auto;border-radius:6px;box-shadow:0 4px 22px #0008;padding:5px;}
 .dismiss {width:100%;text-align:right;background:transparent;color:inherit;cursor:pointer;padding:6px;}
</style>
