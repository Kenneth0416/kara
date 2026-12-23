type Snapshot = {now: {qid:number}|null; loading:boolean; dual:boolean; original:boolean};
type StoragePair = {get(k:string):string|null;set(k:string,v:string):void};
export function rememberVocals(storage:StoragePair, apply:(qid:number,original:boolean)=>void) {
  const key="kara.vocal.original";
  let saved=storage.get(key);
  let active:number|null=null;
  let last:boolean|undefined;
  return (s:Snapshot)=>{
    if(!s.now || !s.dual || s.loading) {active=null;last=undefined;return;}
    const id=s.now.qid;
    if(active!==id){
      active=id;
      last=s.original;
      // Legacy builds always start a new dual track in accompaniment mode.
      if(saved!==null && s.original!==(saved==="1")){
        apply(id,saved==="1");
        return;
      }
    }else if(last===s.original) return;
    last=s.original;
    const value=s.original?"1":"0";
    if(saved!==value){saved=value;storage.set(key,value);}
  };
}
