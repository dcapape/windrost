//! Topologies: which streams go to which outputs, and what is put in between.

use crate::attributes::{self, Store};
use crate::buffers::collection;
use crate::common::*;
use crate::has_attributes;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use windows::core::IUnknownImpl;

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

/// What a node is joined to, with its place in the other one. Those behind are not counted: they
/// say it when they go.
#[derive(Default)]
struct Links {
    inputs: Vec<Option<(*mut c_void, u32)>>,
    outputs: Vec<Option<(IMFTopologyNode, u32)>>,
    input_types: Vec<Option<IMFMediaType>>,
    output_types: Vec<Option<IMFMediaType>>,
    object: Option<IUnknown>,
}

#[implement(IMFTopologyNode)]
pub struct Node {
    store: Store,
    kind: MF_TOPOLOGY_TYPE,
    id: AtomicU64,
    links: Mutex<Links>,
}

#[implement(IMFTopology)]
pub struct Topology {
    store: Store,
    id: AtomicU64,
    nodes: Mutex<Vec<IMFTopologyNode>>,
}

has_attributes! { Node_Impl Topology_Impl }

fn place<T>(list: &mut Vec<Option<T>>, index: u32) -> Result<&mut Option<T>> {
    /// Nobody has more branches than this.
    const MOST: u32 = 1024;
    if index >= MOST {
        return fail(E_INVALIDARG);
    }
    let index = index as usize;
    if list.len() <= index {
        list.resize_with(index + 1, || None);
    }
    Ok(&mut list[index])
}

fn own(node: &IMFTopologyNode) -> Result<&Node> {
    let own = node
        .cast_object_ref::<Node>()
        .map_err(|_| Error::from_hresult(E_INVALIDARG))?;
    Ok(own)
}

impl Node {
    /// Lets go of one of the following.
    fn part(&self, index: u32) -> Result<()> {
        let old = lock(&self.links)
            .outputs
            .get_mut(index as usize)
            .and_then(Option::take);
        let (next, input) = old.ok_or(Error::from_hresult(MF_E_NOT_FOUND))?;
        if let Some(input) = lock(&own(&next)?.links).inputs.get_mut(input as usize) {
            *input = None;
        }
        Ok(())
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let count = lock(&self.links).outputs.len() as u32;
        (0..count).for_each(|index| {
            let _ = self.part(index);
        });
    }
}

impl IMFTopologyNode_Impl for Node_Impl {
    fn SetObject(&self, object: Ref<IUnknown>) -> Result<()> {
        let old = std::mem::replace(&mut lock(&self.links).object, object.cloned());
        drop(old);
        Ok(())
    }
    fn GetObject(&self) -> Result<IUnknown> {
        lock(&self.links)
            .object
            .clone()
            .ok_or(Error::from_hresult(E_FAIL))
    }
    fn GetNodeType(&self) -> Result<MF_TOPOLOGY_TYPE> {
        Ok(self.kind)
    }
    fn GetTopoNodeID(&self) -> Result<u64> {
        Ok(self.id.load(Relaxed))
    }
    fn SetTopoNodeID(&self, id: u64) -> Result<()> {
        self.id.store(id, Relaxed);
        Ok(())
    }
    fn GetInputCount(&self) -> Result<u32> {
        Ok(lock(&self.links).inputs.len() as u32)
    }
    fn GetOutputCount(&self) -> Result<u32> {
        Ok(lock(&self.links).outputs.len() as u32)
    }
    fn ConnectOutput(&self, index: u32, next: Ref<IMFTopologyNode>, input: u32) -> Result<()> {
        let next = next.ok()?;
        let node = own(next)?;
        let this: IMFTopologyNode = self.to_object().to_interface();
        if self.kind == MF_TOPOLOGY_OUTPUT_NODE || node.kind == MF_TOPOLOGY_SOURCESTREAM_NODE {
            return fail(E_FAIL);
        }
        let _ = self.part(index);
        // Whoever was before it lets go of it.
        let before = lock(&node.links)
            .inputs
            .get(input as usize)
            .cloned()
            .flatten();
        if let Some((before, output)) = before {
            // SAFETY: while it is there, that node is alive.
            let before = unsafe { IMFTopologyNode::from_raw_borrowed(&before).cloned() };
            if let Some(before) = before {
                let _ = own(&before)?.part(output);
            }
        }
        *place(&mut lock(&node.links).inputs, input)? = Some((this.as_raw(), index));
        *place(&mut lock(&self.links).outputs, index)? = Some((next.clone(), input));
        Ok(())
    }
    fn DisconnectOutput(&self, index: u32) -> Result<()> {
        self.part(index)
    }
    fn GetInput(
        &self,
        index: u32,
        target: OutRef<IMFTopologyNode>,
        output: *mut u32,
    ) -> Result<()> {
        let links = lock(&self.links);
        let link = links.inputs.get(index as usize).cloned().flatten();
        let (node, own) = link.ok_or(Error::from_hresult(MF_E_NOT_FOUND))?;
        // SAFETY: the same, and the caller guarantees the pointers.
        unsafe {
            let node = IMFTopologyNode::from_raw_borrowed(&node).cloned();
            put(output, own);
            target.write(node)
        }
    }
    fn GetOutput(
        &self,
        index: u32,
        target: OutRef<IMFTopologyNode>,
        input: *mut u32,
    ) -> Result<()> {
        let link = lock(&self.links)
            .outputs
            .get(index as usize)
            .cloned()
            .flatten();
        let (node, own) = link.ok_or(Error::from_hresult(MF_E_NOT_FOUND))?;
        // SAFETY: the caller guarantees the pointers.
        unsafe { put(input, own) };
        target.write(Some(node))
    }
    fn SetOutputPrefType(&self, index: u32, kind: Ref<IMFMediaType>) -> Result<()> {
        *place(&mut lock(&self.links).output_types, index)? = kind.cloned();
        Ok(())
    }
    fn GetOutputPrefType(&self, index: u32) -> Result<IMFMediaType> {
        let kind = lock(&self.links)
            .output_types
            .get(index as usize)
            .cloned()
            .flatten();
        kind.ok_or(Error::from_hresult(E_FAIL))
    }
    fn SetInputPrefType(&self, index: u32, kind: Ref<IMFMediaType>) -> Result<()> {
        *place(&mut lock(&self.links).input_types, index)? = kind.cloned();
        Ok(())
    }
    fn GetInputPrefType(&self, index: u32) -> Result<IMFMediaType> {
        let kind = lock(&self.links)
            .input_types
            .get(index as usize)
            .cloned()
            .flatten();
        kind.ok_or(Error::from_hresult(E_FAIL))
    }
    fn CloneFrom(&self, from: Ref<IMFTopologyNode>) -> Result<()> {
        let from = from.ok()?;
        let other = own(from)?;
        if other.kind != self.kind {
            return fail(MF_E_INVALIDREQUEST);
        }
        let this: IMFTopologyNode = self.to_object().to_interface();
        let this = this.cast()?;
        other.store.copy_to(&this)?;
        self.id.store(other.id.load(Relaxed), Relaxed);
        let (object, inputs, outputs) = {
            let links = lock(&other.links);
            (
                links.object.clone(),
                links.input_types.clone(),
                links.output_types.clone(),
            )
        };
        let mut links = lock(&self.links);
        (links.object, links.input_types, links.output_types) = (object, inputs, outputs);
        Ok(())
    }
}

pub fn node(kind: MF_TOPOLOGY_TYPE) -> IMFTopologyNode {
    let id = AtomicU64::new(next_id() << 32 | 1);
    Node {
        store: Store::default(),
        kind,
        id,
        links: Mutex::default(),
    }
    .into()
}

pub fn topology() -> IMFTopology {
    let id = AtomicU64::new(next_id());
    Topology {
        store: Store::default(),
        id,
        nodes: Mutex::default(),
    }
    .into()
}

pub fn nodes_of(from: &IMFTopology) -> Result<Vec<IMFTopologyNode>> {
    // SAFETY: calls to objects.
    unsafe {
        (0..from.GetNodeCount()?)
            .map(|index| from.GetNode(index))
            .collect()
    }
}

impl Topology {
    fn of_type(&self, kind: MF_TOPOLOGY_TYPE) -> Result<IMFCollection> {
        let nodes = lock(&self.nodes).clone();
        // SAFETY: the same.
        let is_own = |node: &IMFTopologyNode| unsafe { node.GetNodeType() }.ok() == Some(kind);
        let nodes = nodes
            .into_iter()
            .filter(is_own)
            .filter_map(|node| node.cast().ok());
        Ok(collection(nodes.collect()))
    }
}

impl IMFTopology_Impl for Topology_Impl {
    fn GetTopologyID(&self) -> Result<u64> {
        Ok(self.id.load(Relaxed))
    }
    fn AddNode(&self, node: Ref<IMFTopologyNode>) -> Result<()> {
        let node = node.ok()?;
        // SAFETY: the same.
        let id = unsafe { node.GetTopoNodeID()? };
        if self.GetNodeByID(id).is_ok() {
            return fail(E_INVALIDARG);
        }
        lock(&self.nodes).push(node.clone());
        Ok(())
    }
    fn RemoveNode(&self, node: Ref<IMFTopologyNode>) -> Result<()> {
        let node = node.ok()?;
        let mut nodes = lock(&self.nodes);
        let index = nodes.iter().position(|own| own == node);
        let old = nodes.remove(index.ok_or(Error::from_hresult(E_INVALIDARG))?);
        drop(nodes);
        drop(old);
        Ok(())
    }
    fn GetNodeCount(&self) -> Result<u16> {
        Ok(lock(&self.nodes).len() as u16)
    }
    fn GetNode(&self, index: u16) -> Result<IMFTopologyNode> {
        let node = lock(&self.nodes).get(index as usize).cloned();
        node.ok_or(Error::from_hresult(MF_E_INVALIDINDEX))
    }
    fn Clear(&self) -> Result<()> {
        let old = std::mem::take(&mut *lock(&self.nodes));
        drop(old);
        Ok(())
    }
    fn CloneFrom(&self, from: Ref<IMFTopology>) -> Result<()> {
        let from = from.ok()?;
        let nodes = nodes_of(from)?;
        // SAFETY: the same.
        unsafe {
            let mut copies = Vec::new();
            for old in &nodes {
                let copy = node(old.GetNodeType()?);
                copy.CloneFrom(old)?;
                copies.push(copy);
            }
            for (old, copy) in nodes.iter().zip(&copies) {
                for output in 0..old.GetOutputCount()? {
                    let (mut next, mut input) = (None, 0);
                    if old.GetOutput(output, &mut next, &mut input).is_err() {
                        continue;
                    }
                    let index = nodes.iter().position(|node| Some(node) == next.as_ref());
                    if let Some(index) = index {
                        copy.ConnectOutput(output, &copies[index], input)?;
                    }
                }
            }
            let this: IMFTopology = self.to_object().to_interface();
            let this = this.cast()?;
            for (key, value) in attributes::all(&from.cast()?)? {
                attributes::set_in(&this, &key, &value)?;
            }
            self.id.store(from.GetTopologyID()?, Relaxed);
            let old = std::mem::replace(&mut *lock(&self.nodes), copies);
            drop(old);
        }
        Ok(())
    }
    fn GetNodeByID(&self, id: u64) -> Result<IMFTopologyNode> {
        let nodes = lock(&self.nodes).clone();
        // SAFETY: the same.
        let found = nodes
            .into_iter()
            .find(|n| unsafe { n.GetTopoNodeID() }.ok() == Some(id));
        found.ok_or(Error::from_hresult(MF_E_NOT_FOUND))
    }
    fn GetSourceNodeCollection(&self) -> Result<IMFCollection> {
        self.of_type(MF_TOPOLOGY_SOURCESTREAM_NODE)
    }
    fn GetOutputNodeCollection(&self) -> Result<IMFCollection> {
        self.of_type(MF_TOPOLOGY_OUTPUT_NODE)
    }
}

/// The one that fills in what is missing. The session is the one that does it when it is given to
/// it, so here only what cannot be joined is looked at.
#[implement(IMFTopoLoader)]
struct Loader;

impl IMFTopoLoader_Impl for Loader_Impl {
    fn Load(
        &self,
        from: Ref<IMFTopology>,
        target: OutRef<IMFTopology>,
        _now: Ref<IMFTopology>,
    ) -> Result<()> {
        let from = from.ok()?;
        crate::session::check(from)?;
        let copy = topology();
        // SAFETY: the same.
        unsafe { copy.CloneFrom(from)? };
        target.write(Some(copy))
    }
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateTopology(target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe { give(target, topology()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateTopologyNode(
    kind: MF_TOPOLOGY_TYPE,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give(target, node(kind)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateTopoLoader(target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe { give(target, IMFTopoLoader::from(Loader)) })
}
