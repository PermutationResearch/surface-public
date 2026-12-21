"""Call a guest override of a platform method. The platform's own base method does nothing."""


def override(vm,obj,name,result,params,values,depth,default=None):
    owner = obj.kind
    for _ in range(32):
        key = owner,name,result,params
        if key in vm.code:
            vm.initialize(owner,depth+1)
            return vm.execute(key,[obj,*values],depth+1)
        if owner not in vm.parents:
            break
        owner = vm.parents[owner]
    return default
