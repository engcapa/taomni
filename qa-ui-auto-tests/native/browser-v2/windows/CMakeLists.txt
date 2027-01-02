cmake_minimum_required(VERSION 3.24)
project(TaomniCefQa LANGUAGES C CXX)

if(NOT WIN32 OR NOT MSVC OR NOT CMAKE_SIZEOF_VOID_P EQUAL 8)
  message(FATAL_ERROR "The QA prototype requires Windows x64 and MSVC")
endif()
if(NOT CMAKE_BUILD_TYPE STREQUAL "Release")
  message(FATAL_ERROR "Use a Release build with the pinned SDK")
endif()
if(NOT IS_ABSOLUTE "${CEF_ROOT}")
  message(FATAL_ERROR "Pass the verified local CEF_ROOT")
endif()

list(APPEND CMAKE_MODULE_PATH "${CEF_ROOT}/cmake")
find_package(CEF REQUIRED)
if(NOT USE_SANDBOX OR USE_INSTALLER OR NOT PROJECT_ARCH STREQUAL "x86_64")
  message(FATAL_ERROR "Only bundled Windows x64 CEF with the sandbox is supported")
endif()

add_subdirectory("${CEF_LIBCEF_DLL_WRAPPER_PATH}" wrapper)
if(TAO_CHECK_ENGINE_LINK)
  include(../surface/engine_link.cmake)
endif()
add_library(taomni_cef_qa SHARED client.cc)
SET_LIBRARY_TARGET_PROPERTIES(taomni_cef_qa)
# The unsigned SDK blank controls must never contain a document engine.
# List the sources here so the signed build has no unrecorded CMake input.
if(TAO_SIGNED_ENGINE)
  set(native "${CMAKE_CURRENT_LIST_DIR}/../../../../src-tauri/plugins/tao-browser/native")
  add_library(tao_signed_page OBJECT
    "${native}/page.cc" "${native}/page_dialogs.cc" "${native}/blank_popup.cc" "${native}/context.cc" "${native}/channel.cc"
    "${native}/downloads.cc" "${native}/download_range.cc" "${native}/transport.cc" "${native}/session.cc"
    "${native}/engine.cc" "${native}/devtools.cc" "${native}/views_dock.cc"
    "${native}/source_capture.cc" "${native}/source_text.cc" "${native}/source_view.cc"
    "${native}/page_source.cc" "${native}/diagnostic_window.cc" "${native}/web_policy.cc" "${native}/media_access.cc"
    "${native}/system_capture.cc" "${native}/stop_capture.cc")
  target_include_directories(tao_signed_page PRIVATE "${CEF_ROOT}")
  target_compile_features(tao_signed_page PRIVATE cxx_std_20)
  target_compile_definitions(tao_signed_page PRIVATE CEF_USE_SANDBOX CEF_API_VERSION=15800
    UNICODE _UNICODE NOMINMAX)
  target_compile_options(tao_signed_page PRIVATE /guard:cf /utf-8 /EHsc)
  set_target_properties(tao_signed_page PROPERTIES MSVC_RUNTIME_LIBRARY MultiThreaded)
  target_sources(taomni_cef_qa PRIVATE $<TARGET_OBJECTS:tao_signed_page>)
  target_compile_definitions(taomni_cef_qa PRIVATE TAO_SIGNED_ENGINE)
endif()
target_link_libraries(taomni_cef_qa PRIVATE libcef_dll_wrapper "${CEF_LIB_RELEASE}" ${CEF_STANDARD_LIBS} ws2_32 windowsapp)
target_link_options(taomni_cef_qa PRIVATE /Brepro /guard:cf /DYNAMICBASE /NXCOMPAT)

# A separate comparison entry owns a second Job and an authenticated local
# pipe. It must not link libcef, the wrapper library or the CEF client.
add_executable(taomni_cef_host_qa WIN32 host.cc)
target_compile_features(taomni_cef_host_qa PRIVATE cxx_std_20)
target_compile_definitions(taomni_cef_host_qa PRIVATE UNICODE _UNICODE WIN32_LEAN_AND_MEAN NOMINMAX)
target_compile_options(taomni_cef_host_qa PRIVATE /W4 /WX /utf-8 /guard:cf)
target_link_libraries(taomni_cef_host_qa PRIVATE bcrypt wintrust shell32)
target_link_options(taomni_cef_host_qa PRIVATE /Brepro /guard:cf /DYNAMICBASE /NXCOMPAT)
set_property(TARGET taomni_cef_host_qa PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded")

enable_testing()
add_executable(surface_commands ../surface/command_test.cc)
target_compile_features(surface_commands PRIVATE cxx_std_20)
add_test(NAME surface_commands COMMAND surface_commands)
add_executable(taomni_cef_qa_paths qa_profile_test.cc)
target_compile_features(taomni_cef_qa_paths PRIVATE cxx_std_20)
target_compile_definitions(taomni_cef_qa_paths PRIVATE UNICODE _UNICODE WIN32_LEAN_AND_MEAN NOMINMAX)
target_compile_options(taomni_cef_qa_paths PRIVATE /W4 /WX /utf-8)
add_test(NAME isolated_profile COMMAND taomni_cef_qa_paths)

add_executable(taomni_cef_qa_services qa_services_test.cc)
target_compile_features(taomni_cef_qa_services PRIVATE cxx_std_20)
target_compile_options(taomni_cef_qa_services PRIVATE /W4 /WX /utf-8)
add_test(NAME refused_services COMMAND taomni_cef_qa_services)
