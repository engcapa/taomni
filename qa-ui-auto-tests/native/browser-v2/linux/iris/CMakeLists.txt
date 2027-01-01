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

# The QA2 host cannot authenticate the fixed hardware protocol.
set_property(TARGET taomni_cef_host_qa PROPERTY SOURCES "${CMAKE_CURRENT_SOURCE_DIR}/host.cc")
target_compile_definitions(taomni_cef_host_qa PRIVATE TAO_LINUX_IRIS=1)
target_compile_options(taomni_cef_host_qa PRIVATE -Wall -Wextra -Werror)

# CEF-free check of the exact EGL backend before any browser is launched.
add_executable(iris_preflight preflight.cc)
target_compile_features(iris_preflight PRIVATE cxx_std_20)
target_compile_options(iris_preflight PRIVATE -Wall -Wextra -Werror)
target_link_libraries(iris_preflight PRIVATE EGL)

enable_testing()
add_executable(iris_relay_test test_relay.cc)
target_compile_features(iris_relay_test PRIVATE cxx_std_20)
target_compile_options(iris_relay_test PRIVATE -Wall -Wextra -Werror)
add_test(NAME iris_relay_test COMMAND iris_relay_test)
