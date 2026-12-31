cmake_minimum_required(VERSION 3.24)
project(LinuxIrisBlank LANGUAGES C CXX)
if(NOT CMAKE_SYSTEM_NAME STREQUAL "Linux" OR NOT CMAKE_SYSTEM_PROCESSOR STREQUAL "x86_64"
   OR TAO_CPU_BLANK OR NOT USE_SANDBOX OR NOT TAO_BLANK_ONLY)
  message(FATAL_ERROR "Requires Linux x64, USE_SANDBOX=ON and TAO_BLANK_ONLY=ON")
endif()
get_filename_component(surface "${CMAKE_CURRENT_SOURCE_DIR}/../../surface" ABSOLUTE)
add_subdirectory("${surface}" surface)
set_property(TARGET taomni_cef_qa PROPERTY SOURCES
             "${surface}/linux_main.cc" "${surface}/linux_fixed_app.cc")
target_compile_definitions(taomni_cef_qa PRIVATE TAO_LINUX_FIXED_TREE=1 TAO_LINUX_IRIS=1)
