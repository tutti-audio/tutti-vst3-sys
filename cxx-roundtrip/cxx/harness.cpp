// Objects built from Steinberg's headers with the platform's C++ compiler. The Rust tests call
// them through the generated vtables, and the C++ side calls Rust host objects through the
// headers' virtual calls: the compiler's layout of a vtable is the oracle.
//
// Nothing here uses `funknown.cpp`: the objects implement FUnknown by hand and compare interface
// ids by the `*_iid` byte arrays the headers declare.

#include <cstdint>
#include <cstring>
#include <string>
#include <type_traits>

#include "pluginterfaces/base/funknown.h"
#include "pluginterfaces/base/ipluginbase.h"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstcomponent.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/ivsthostapplication.h"
#include "pluginterfaces/vst/ivstmidimapping2.h"
#include "pluginterfaces/vst/ivstnoteexpression.h"

// Steinberg's own size and alignment checks of the structs: their `static_assert`s are compiled
// by the platform's C++ compiler, so a header that changes a struct fails this build.
// `vststructsizecheck.h` is a copy of the SDK's (see NOTICE); it includes the headers it checks.
#include "pluginterfaces/base/typesizecheck.h"
#include "vststructsizecheck.h"

#if defined(_WIN32)
#define EXPORT extern "C" __declspec(dllexport)
#else
#define EXPORT extern "C" __attribute__((visibility("default")))
#endif

using namespace Steinberg;

namespace {

bool same(const TUID a, const TUID b) { return std::memcmp(a, b, sizeof(TUID)) == 0; }

// A plugin component: IComponent (-> IPluginBase -> FUnknown) and IMidiLearn2, so a query for the
// second interface answers a different pointer into the same object. Every call is logged.
class Plugin : public Vst::IComponent, public Vst::IMidiLearn2
{
public:
	Plugin () : refs (1) {}

	// FUnknown, once for both bases.
	tresult PLUGIN_API queryInterface (const TUID iid, void** obj) override
	{
		if (!obj)
			return kInvalidArgument;
		*obj = nullptr;
		log ("queryInterface;");
		if (same (iid, FUnknown_iid) || same (iid, IPluginBase_iid) || same (iid, Vst::IComponent_iid))
			*obj = static_cast<Vst::IComponent*> (this);
		else if (same (iid, Vst::IMidiLearn2_iid))
			*obj = static_cast<Vst::IMidiLearn2*> (this);
		else
			return kNoInterface;
		++refs;
		return kResultOk;
	}
	uint32 PLUGIN_API addRef () override { return ++refs; }
	uint32 PLUGIN_API release () override
	{
		uint32 now = --refs;
		if (now == 0)
			delete this;
		return now;
	}

	// IPluginBase
	tresult PLUGIN_API initialize (FUnknown* context) override
	{
		log (context ? "initialize(context);" : "initialize(null);");
		return kResultOk;
	}
	tresult PLUGIN_API terminate () override
	{
		log ("terminate;");
		return kResultOk;
	}

	// IComponent
	tresult PLUGIN_API getControllerClassId (TUID classId) override
	{
		log ("getControllerClassId;");
		for (int i = 0; i < 16; ++i)
			classId[i] = static_cast<char> (0xA0 + i);
		return kResultOk;
	}
	tresult PLUGIN_API setIoMode (Vst::IoMode mode) override
	{
		log ("setIoMode(" + std::to_string (static_cast<int> (mode)) + ");");
		return kResultOk;
	}
	int32 PLUGIN_API getBusCount (Vst::MediaType type, Vst::BusDirection dir) override
	{
		log ("getBusCount(" + std::to_string (type) + "," + std::to_string (dir) + ");");
		return type == Vst::kAudio ? (dir == Vst::kInput ? 2 : 1) : 0;
	}
	tresult PLUGIN_API getBusInfo (Vst::MediaType type, Vst::BusDirection dir, int32 index,
	                               Vst::BusInfo& bus) override
	{
		log ("getBusInfo(" + std::to_string (type) + "," + std::to_string (dir) + "," +
		     std::to_string (index) + ");");
		if (type != Vst::kAudio || index < 0 || index > 1)
			return kInvalidArgument;
		bus.mediaType = type;
		bus.direction = dir;
		bus.channelCount = index == 0 ? 2 : 6;
		// "Main \u00e9\u4e2d" in UTF-16, ended by a zero: not ASCII, to catch a char16 width mistake.
		const Vst::TChar name[] = {'M', 'a', 'i', 'n', ' ', 0x00E9, 0x4E2D, 0};
		std::memset (bus.name, 0, sizeof (bus.name));
		std::memcpy (bus.name, name, sizeof (name));
		bus.busType = index == 0 ? Vst::kMain : Vst::kAux;
		bus.flags = Vst::BusInfo::kDefaultActive;
		return kResultOk;
	}
	tresult PLUGIN_API getRoutingInfo (Vst::RoutingInfo&, Vst::RoutingInfo&) override
	{
		log ("getRoutingInfo;");
		return kNotImplemented;
	}
	tresult PLUGIN_API activateBus (Vst::MediaType type, Vst::BusDirection dir, int32 index,
	                                TBool state) override
	{
		log ("activateBus(" + std::to_string (type) + "," + std::to_string (dir) + "," +
		     std::to_string (index) + "," + std::to_string (state) + ");");
		return kResultOk;
	}
	tresult PLUGIN_API setActive (TBool state) override
	{
		log ("setActive(" + std::to_string (state) + ");");
		return kResultOk;
	}
	tresult PLUGIN_API setState (IBStream*) override
	{
		log ("setState;");
		return kResultOk;
	}
	tresult PLUGIN_API getState (IBStream*) override
	{
		log ("getState;");
		return kResultOk;
	}

	// IMidiLearn2: `Midi2Controller` arrives by value.
	tresult PLUGIN_API onLiveMidi2ControllerInput (Vst::BusIndex index, Vst::MidiChannel channel,
	                                               Vst::Midi2Controller midiCC) override
	{
		log ("midi2(" + std::to_string (index) + "," + std::to_string (channel) + "," +
		     std::to_string (midiCC.bank) + "," + std::to_string (midiCC.registered) + "," +
		     std::to_string (midiCC.index) + ");");
		return kResultOk;
	}
	tresult PLUGIN_API onLiveMidi1ControllerInput (Vst::BusIndex index, Vst::MidiChannel channel,
	                                               Vst::CtrlNumber midiCC) override
	{
		log ("midi1(" + std::to_string (index) + "," + std::to_string (channel) + "," +
		     std::to_string (midiCC) + ");");
		return kResultOk;
	}

	void log (const std::string& entry) { calls += entry; }

	uint32 refs;
	std::string calls;
};

}

// The component's `IComponent` interface, with one reference.
EXPORT Vst::IComponent* cxx_plugin_new ()
{
	return static_cast<Vst::IComponent*> (new Plugin ());
}

// The calls the object has seen, `name(args);` each, in order. Valid until the next call on it.
// `object` is the object's `FUnknown` identity (any of its interface pointers is converted).
EXPORT const char* cxx_plugin_calls (Vst::IComponent* component)
{
	return static_cast<Plugin*> (component)->calls.c_str ();
}

EXPORT uint32 cxx_plugin_refs (Vst::IComponent* component)
{
	return static_cast<Plugin*> (component)->refs;
}

// ---------------------------------------------------------------------------------------------
// The C++ side as the caller of a Rust host object.

// Fails with a nonzero code naming the first check that failed; zero when all held.
EXPORT int cxx_call_host (FUnknown* host, int* component_handler_edits)
{
	// Identity: the FUnknown asked of the FUnknown is itself.
	FUnknown* again = nullptr;
	if (host->queryInterface (FUnknown_iid, reinterpret_cast<void**> (&again)) != kResultOk)
		return 1;
	if (again != host)
		return 2;
	again->release ();

	// The first interface, by virtual calls through IHostApplication.
	Vst::IHostApplication* app = nullptr;
	if (host->queryInterface (Vst::IHostApplication_iid, reinterpret_cast<void**> (&app)) !=
	    kResultOk)
		return 4;
	if (static_cast<void*> (app) != static_cast<void*> (host))
		return 5;
	Vst::String128 name;
	std::memset (name, 0, sizeof (name));
	if (app->getName (name) != kResultOk)
		return 6;
	const Vst::TChar expected[] = {'T', 'u', 't', 't', 'i', 0x00E9, 0x4E2D, 0};
	if (std::memcmp (name, expected, sizeof (expected)) != 0)
		return 7;
	app->release ();

	// A second interface: a different pointer into the same object.
	Vst::IComponentHandler* handler = nullptr;
	if (host->queryInterface (Vst::IComponentHandler_iid, reinterpret_cast<void**> (&handler)) !=
	    kResultOk)
		return 8;
	if (static_cast<void*> (handler) == static_cast<void*> (host))
		return 9;
	if (handler->beginEdit (7) != kResultOk)
		return 10;
	if (handler->performEdit (7, 0.25) != kResultOk)
		return 11;
	if (handler->endEdit (7) != 4242)
		return 12;
	if (handler->restartComponent (0x55) != kResultOk)
		return 13;
	*component_handler_edits = 3;

	// From the second interface, FUnknown is again the first interface's pointer.
	FUnknown* identity = nullptr;
	if (handler->queryInterface (FUnknown_iid, reinterpret_cast<void**> (&identity)) != kResultOk)
		return 14;
	if (identity != host)
		return 15;
	identity->release ();

	// An interface the object does not have: kNoInterface, and `*obj` is null.
	void* nothing = reinterpret_cast<void*> (0x1);
	if (handler->queryInterface (Vst::IComponent_iid, &nothing) != kNoInterface)
		return 16;
	if (nothing != nullptr)
		return 17;

	// The third interface, with a pointer argument.
	IPlugFrame* frame = nullptr;
	if (handler->queryInterface (IPlugFrame_iid, reinterpret_cast<void**> (&frame)) != kResultOk)
		return 18;
	ViewRect rect (1, 2, 3, 4);
	if (frame->resizeView (nullptr, &rect) != kResultOk)
		return 19;
	frame->release ();

	handler->release ();
	return 0;
}

// ---------------------------------------------------------------------------------------------
// What the compiler gives the headers' constants and enums on this OS.

// The result codes, in the order of funknown.h: ok, false, no interface, invalid argument, not
// implemented, internal error, not initialized, out of memory.
EXPORT void cxx_tresults (int32* out)
{
	out[0] = kResultOk;
	out[1] = kResultFalse;
	out[2] = kNoInterface;
	out[3] = kInvalidArgument;
	out[4] = kNotImplemented;
	out[5] = kInternalError;
	out[6] = kNotInitialized;
	out[7] = kOutOfMemory;
}

template <class E>
void describe (int* out, int index)
{
	out[2 * index] = static_cast<int> (sizeof (typename std::underlying_type<E>::type));
	out[2 * index + 1] = std::is_signed<typename std::underlying_type<E>::type>::value ? 1 : 0;
}

// The size in bytes and the signedness of the type under each of these enums, in this order:
// MediaTypes, BusDirections, BusTypes, IoModes, ComponentFlags, ProcessModes, RestartFlags,
// ParameterInfo::ParameterFlags.
EXPORT void cxx_enums (int* out)
{
	describe<Vst::MediaTypes> (out, 0);
	describe<Vst::BusDirections> (out, 1);
	describe<Vst::BusTypes> (out, 2);
	describe<Vst::IoModes> (out, 3);
	describe<Vst::ComponentFlags> (out, 4);
	describe<Vst::ProcessModes> (out, 5);
	describe<Vst::RestartFlags> (out, 6);
	describe<Vst::ParameterInfo::ParameterFlags> (out, 7);
}

// ---------------------------------------------------------------------------------------------
// The size and alignment the compiler gives each struct `vststructsizecheck.h` checks, in the
// order of its `SMTG_TYPE_SIZE_CHECK` lines (duplicates of that list are the Rust test's to
// catch: it compares the names and the count).

namespace {

struct StructInfo
{
	const char* name;
	size_t size;
	size_t align;
};

#define SMTG_STRUCT(Type) {#Type, sizeof (Steinberg::Type), alignof (Steinberg::Type)},
#define SMTG_VST_STRUCT(Type) {#Type, sizeof (Steinberg::Vst::Type), alignof (Steinberg::Vst::Type)},

const StructInfo struct_infos[] = {
    SMTG_STRUCT (PFactoryInfo)
    SMTG_STRUCT (PClassInfo)
    SMTG_STRUCT (PClassInfo2)
    SMTG_STRUCT (PClassInfoW)
    SMTG_VST_STRUCT (ProcessSetup)
    SMTG_VST_STRUCT (AudioBusBuffers)
    SMTG_VST_STRUCT (ProcessData)
    SMTG_VST_STRUCT (BusInfo)
    SMTG_VST_STRUCT (RoutingInfo)
    SMTG_VST_STRUCT (IContextMenuItem)
    SMTG_VST_STRUCT (ParameterInfo)
    SMTG_VST_STRUCT (NoteOnEvent)
    SMTG_VST_STRUCT (NoteOffEvent)
    SMTG_VST_STRUCT (DataEvent)
    SMTG_VST_STRUCT (PolyPressureEvent)
    SMTG_VST_STRUCT (ChordEvent)
    SMTG_VST_STRUCT (ScaleEvent)
    SMTG_VST_STRUCT (LegacyMIDICCOutEvent)
    SMTG_VST_STRUCT (Event)
    SMTG_VST_STRUCT (NoteExpressionValueDescription)
    SMTG_VST_STRUCT (NoteExpressionValueEvent)
    SMTG_VST_STRUCT (NoteExpressionTextEvent)
    SMTG_VST_STRUCT (NoteExpressionTypeInfo)
    SMTG_VST_STRUCT (KeyswitchInfo)
    SMTG_VST_STRUCT (FrameRate)
    SMTG_VST_STRUCT (Chord)
    SMTG_VST_STRUCT (ProcessContext)
    SMTG_VST_STRUCT (RepresentationInfo)
    SMTG_VST_STRUCT (UnitInfo)
    SMTG_VST_STRUCT (ProgramListInfo)};

}

EXPORT int cxx_struct_count ()
{
	return static_cast<int> (sizeof (struct_infos) / sizeof (struct_infos[0]));
}

// The name (NUL-terminated, static), size and alignment of struct `index`.
EXPORT void cxx_struct_info (int index, const char** name, uint64_t* size, uint64_t* align)
{
	*name = struct_infos[index].name;
	*size = struct_infos[index].size;
	*align = struct_infos[index].align;
}

// The pinned host object, over-released: the C++ side releases references it does not own and
// calls the object afterwards. Zero when every call still answered; nonzero names the failure.
EXPORT int cxx_overrelease_host (FUnknown* host)
{
	Vst::IHostApplication* app = nullptr;
	if (host->queryInterface (Vst::IHostApplication_iid, reinterpret_cast<void**> (&app)) !=
	    kResultOk)
		return 1;
	// One reference is ours; the rest are the plugin's mistake.
	for (int i = 0; i < 50; ++i)
		app->release ();

	// The object is still there: virtual calls and queries answer.
	Vst::String128 name;
	std::memset (name, 0, sizeof (name));
	if (app->getName (name) != kResultOk)
		return 2;
	const Vst::TChar expected[] = {'T', 'u', 't', 't', 'i', 0x00E9, 0x4E2D, 0};
	if (std::memcmp (name, expected, sizeof (expected)) != 0)
		return 3;
	Vst::IComponentHandler* handler = nullptr;
	if (app->queryInterface (Vst::IComponentHandler_iid, reinterpret_cast<void**> (&handler)) !=
	    kResultOk)
		return 4;
	if (handler->beginEdit (9) != kResultOk)
		return 5;
	handler->release ();
	handler->release ();
	if (handler->endEdit (9) != 4242)
		return 6;
	return 0;
}
