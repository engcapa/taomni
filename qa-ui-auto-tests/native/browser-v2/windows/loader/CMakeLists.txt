cmake_minimum_required(VERSION 3.24)
project(TaomniWindowsLoaderControl LANGUAGES CXX)

if(NOT WIN32 OR NOT MSVC OR NOT CMAKE_SIZEOF_VOID_P EQUAL 8 OR NOT CMAKE_BUILD_TYPE STREQUAL "Release")
  message(FATAL_ERROR "Use an x64 Windows MSVC Release build")
endif()

# These two inert controls have no CEF, module, signing or network dependency.
# Keep the DLL an ordinary load-time import so a failure precedes wmain.
add_library(taomni_loader_marker SHARED marker.cc)
add_executable(taomni_loader_control WIN32 control.cc)
# The real bootstrap uses the GUI subsystem. Avoid implicit console hosts
# in the Job while keeping the control's strict wide argument parsing.
target_link_options(taomni_loader_control PRIVATE /ENTRY:wmainCRTStartup)
target_link_libraries(taomni_loader_control PRIVATE taomni_loader_marker userenv advapi32 OneCore)
foreach(target taomni_loader_control taomni_loader_marker)
  set_property(TARGET ${target} PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded")
  target_compile_features(${target} PRIVATE cxx_std_20)
  target_compile_definitions(${target} PRIVATE UNICODE _UNICODE WIN32_LEAN_AND_MEAN NOMINMAX _WIN32_WINNT=0x0A00)
  target_compile_options(${target} PRIVATE /W4 /WX /utf-8 /guard:cf)
  target_link_options(${target} PRIVATE /Brepro /guard:cf /DYNAMICBASE /NXCOMPAT)
endforeach()
